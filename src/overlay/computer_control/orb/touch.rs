//! Lets clicks through the window except exactly on something clickable.
//!
//! The window covers every monitor, so it is click-through by default. While
//! it is shown, a short timer compares the pointer with the rectangles the
//! page reported and takes clicks only while the pointer is on one of them, or
//! while a press that began on one is still held.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_TRANSPARENT,
};

use super::{get_dpi_scale, virtual_screen};
use crate::overlay::computer_control::eyes::Area;
use crate::overlay::utils::mouse_buttons::is_logical_button_down;
use crate::win_raii::lock_unpoisoned;

pub(super) const TICK_MS: u32 = 16;
/// The pointer this close to the orb brings up its controls.
const NEAR: f64 = 46.0;
const GLOW: f64 = 16.0;
const LABEL_EDGE: f64 = 3.0;
/// Its message arrives before the next tick when the release was ours.
const TICKS_UNTIL_LOST: u32 = 2;

/// In page pixels, as the page reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn read(value: &Value) -> Option<Self> {
        let number = |index: usize| value.get(index).and_then(Value::as_f64);
        Some(Self {
            x: number(0)?,
            y: number(1)?,
            width: number(2)?,
            height: number(3)?,
        })
    }

    fn on_desktop(self, scale: f64, origin: (i32, i32), margin: f64) -> Area {
        let margin = margin * scale;
        Area {
            left: origin.0 + (self.x * scale - margin) as i32,
            top: origin.1 + (self.y * scale - margin) as i32,
            width: (self.width * scale + 2.0 * margin) as i32,
            height: (self.height * scale + 2.0 * margin) as i32,
        }
    }

    fn holds(self, (x, y): (f64, f64), margin: f64) -> bool {
        x >= self.x - margin
            && y >= self.y - margin
            && x < self.x + self.width + margin
            && y < self.y + self.height + margin
    }
}

struct Layout {
    /// Buttons, the orb, and the typing box.
    touch: Vec<Rect>,
    /// Written and drawn items by id: hovering one offers to remove it.
    items: Vec<(Rect, String)>,
    /// The orb with its label.
    orb: Vec<Rect>,
    /// What is being said, beside the orb.
    words: Option<Rect>,
    hovered: Option<String>,
    near: bool,
    /// A press that began on this window: for how many ticks the button has
    /// been up without a word of it.
    press: Option<u32>,
}

impl Layout {
    const EMPTY: Self = Self {
        touch: Vec::new(),
        items: Vec::new(),
        orb: Vec::new(),
        words: None,
        hovered: None,
        near: false,
        press: None,
    };
}

static LAYOUT: Mutex<Layout> = Mutex::new(Layout::EMPTY);
/// The assistant's own clicks must land on the app, never on this window.
static HANDS_AT_WORK: AtomicBool = AtomicBool::new(false);

pub(super) fn update(message: &Value) {
    let rects = |field: &str| -> Vec<Rect> {
        let list = message.get(field).and_then(Value::as_array);
        list.into_iter().flatten().filter_map(Rect::read).collect()
    };
    let items = message.get("cover").and_then(Value::as_array);
    let items = items
        .into_iter()
        .flatten()
        .filter_map(|item| Some((Rect::read(item)?, item.get(4)?.as_str()?.to_string())))
        .collect();
    let (touch, orb) = (rects("touch"), rects("orb"));
    let mut layout = lock_unpoisoned(&LAYOUT);
    layout.touch = touch;
    layout.orb = orb;
    layout.words = message.get("words").and_then(Rect::read);
    layout.items = items;
}

/// The user pressed or released the mouse on this window.
pub(super) fn set_pressed(on: bool) {
    lock_unpoisoned(&LAYOUT).press = on.then_some(0);
}

/// The page is gone, and all it reported with it.
pub(super) fn forget_page() {
    *lock_unpoisoned(&LAYOUT) = Layout::EMPTY;
}

/// The button beside the orb that says what is being done.
pub(super) fn label(scale: f64, origin: (i32, i32)) -> Option<Area> {
    let label = lock_unpoisoned(&LAYOUT).orb.get(1).copied()?;
    Some(label.on_desktop(scale, origin, LABEL_EDGE))
}

/// The words beside the orb.
pub(super) fn words(scale: f64, origin: (i32, i32)) -> Option<Area> {
    let words = lock_unpoisoned(&LAYOUT).words?;
    Some(words.on_desktop(scale, origin, LABEL_EDGE))
}

/// Desktop areas covered by drawings, the orb and its words.
pub(super) fn covered(scale: f64, origin: (i32, i32)) -> Vec<Area> {
    let layout = lock_unpoisoned(&LAYOUT);
    let rects = layout.items.iter().map(|(rect, _)| *rect);
    rects
        .chain(layout.orb.iter().copied())
        .chain(layout.words)
        // A little more than the item itself: glow, shadow, and motion.
        .map(|rect| rect.on_desktop(scale, origin, GLOW))
        .collect()
}

/// While the assistant uses the mouse, this window takes no click at all.
/// Takes effect before this returns.
pub(super) fn set_hands_at_work(window: Option<HWND>, on: bool) {
    HANDS_AT_WORK.store(on, Ordering::SeqCst);
    if on && let Some(window) = window {
        set_click_through(window, true);
    }
}

pub(super) fn hands_at_work() -> bool {
    HANDS_AT_WORK.load(Ordering::SeqCst)
}

/// Follow the pointer; returns what the page has to be told.
pub(super) fn tick(window: HWND) -> Option<String> {
    let mut pointer = POINT::default();
    if unsafe { GetCursorPos(&mut pointer) }.is_err() {
        return None;
    }
    let (left, top, _, _) = virtual_screen();
    let scale = get_dpi_scale(window);
    let at = (
        f64::from(pointer.x - left) / scale,
        f64::from(pointer.y - top) / scale,
    );
    let at = (!hands_at_work()).then_some(at);
    let mut layout = lock_unpoisoned(&LAYOUT);
    let lost = layout.is_press_lost(is_logical_button_down(VK_LBUTTON));
    set_click_through(window, !layout.takes_clicks(at));
    let mut script = layout.point_at(at);
    if lost {
        script.push_str("window.cc.endDrag();");
    }
    (!script.is_empty()).then_some(script)
}

impl Layout {
    /// `at` is the user's pointer; there is none while the assistant uses it.
    fn takes_clicks(&self, at: Option<(f64, f64)>) -> bool {
        at.is_some_and(|at| {
            self.press.is_some() || self.touch.iter().any(|rect| rect.holds(at, 1.0))
        })
    }

    /// Whether the button came up while this window let clicks through, so that
    /// another window was told.
    fn is_press_lost(&mut self, is_down: bool) -> bool {
        let Some(ticks_up) = self.press.as_mut() else {
            return false;
        };
        *ticks_up = if is_down { 0 } else { *ticks_up + 1 };
        let is_lost = *ticks_up >= TICKS_UNTIL_LOST;
        if is_lost {
            self.press = None;
        }
        is_lost
    }

    fn point_at(&mut self, at: Option<(f64, f64)>) -> String {
        let on = |rect: &Rect, margin: f64| at.is_some_and(|at| rect.holds(at, margin));
        let mut script = String::new();
        let near = self.orb.iter().any(|rect| on(rect, NEAR));
        if near != self.near {
            self.near = near;
            script.push_str(&format!("Stage.near({near});"));
        }
        // The cross sits on the item's corner, a little outside of it.
        let hovered = self.items.iter().find(|(rect, _)| on(rect, 12.0));
        let hovered = hovered.map(|(_, id)| id.clone());
        if hovered != self.hovered {
            script.push_str(&match &hovered {
                Some(id) => format!("Stage.hover({});", Value::from(id.as_str())),
                None => "Stage.uncross();".to_string(),
            });
            self.hovered = hovered;
        }
        script
    }
}

fn set_click_through(window: HWND, on: bool) {
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        let wanted = if on {
            style | WS_EX_TRANSPARENT.0
        } else {
            style & !WS_EX_TRANSPARENT.0
        };
        if wanted != style {
            SetWindowLongPtrW(window, GWL_EXSTYLE, wanted as isize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn layout() -> Layout {
        let orb = Rect::read(&json!([900, 800, 60, 60])).unwrap();
        Layout {
            touch: vec![orb],
            items: vec![(Rect::read(&json!([100, 100, 200, 50])).unwrap(), "a".into())],
            orb: vec![orb],
            ..Layout::EMPTY
        }
    }

    #[test]
    fn hovering_an_item_offers_its_cross_once() {
        let mut layout = layout();
        assert_eq!(layout.point_at(Some((150.0, 120.0))), "Stage.hover(\"a\");");
        assert_eq!(layout.point_at(Some((160.0, 120.0))), "");
        assert_eq!(layout.point_at(Some((600.0, 400.0))), "Stage.uncross();");
    }

    #[test]
    fn controls_come_up_near_the_orb_but_not_for_the_assistants_own_pointer() {
        let mut layout = layout();
        assert_eq!(layout.point_at(Some((880.0, 780.0))), "Stage.near(true);");
        assert_eq!(layout.point_at(None), "Stage.near(false);");
    }

    #[test]
    fn clicks_beside_the_buttons_go_to_the_app_underneath() {
        let layout = layout();
        assert!(layout.takes_clicks(Some((930.0, 830.0))));
        assert!(!layout.takes_clicks(Some((600.0, 400.0))));
        assert!(!layout.takes_clicks(None));
    }

    #[test]
    fn a_drag_keeps_the_mouse_until_the_button_is_up() {
        let mut layout = layout();
        let elsewhere = Some((600.0, 400.0));
        layout.press = Some(0);
        assert!(!layout.is_press_lost(true));
        assert!(layout.takes_clicks(elsewhere));
        assert!(!layout.takes_clicks(None));
        // The release may still be on its way.
        assert!(!layout.is_press_lost(false));
        assert!(layout.is_press_lost(false));
        assert!(!layout.takes_clicks(elsewhere));
        assert!(!layout.is_press_lost(false));
    }
}
