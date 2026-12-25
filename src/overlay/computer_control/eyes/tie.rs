//! Follows the thing a drawing is about: it moves, scrolls away, is covered by
//! another window, or is gone.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Accessibility::IUIAutomationElement;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetWindowRect, IsIconic, IsWindow, WindowFromPoint,
};

use super::capture::Area;
use crate::overlay::computer_control::orb;

/// A bigger element is a page or a canvas: its frame says nothing about the
/// place inside it, so the window is followed instead.
const LARGEST_ELEMENT: i32 = 420;

pub(in crate::overlay::computer_control) struct Tie {
    window: HWND,
    window_start: Area,
    element: Option<(IUIAutomationElement, Area)>,
    point: (i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum Place {
    /// Moved by this much since the tie was made.
    Seen(i32, i32),
    /// Covered, scrolled out, or minimized; it may come back.
    Hidden,
    Gone,
}

impl Tie {
    pub(super) fn new(element: Option<IUIAutomationElement>, point: (i32, i32)) -> Option<Self> {
        let window = window_at(point)?;
        let element = element.and_then(|element| {
            let area = element_area(&element)?;
            (!area.is_empty() && area.height <= LARGEST_ELEMENT).then_some((element, area))
        });
        Some(Self {
            window,
            window_start: window_area(window)?,
            element,
            point,
        })
    }

    pub(in crate::overlay::computer_control) fn has_window(&self) -> bool {
        unsafe { IsWindow(Some(self.window)).as_bool() }
    }

    pub(in crate::overlay::computer_control) fn is_in_window_of(&self, other: &Self) -> bool {
        self.window == other.window
    }

    pub(in crate::overlay::computer_control) fn place(&self) -> Place {
        if !self.has_window() {
            return Place::Gone;
        }
        if unsafe { IsIconic(self.window) }.as_bool() {
            return Place::Hidden;
        }
        let (start, now) = match &self.element {
            Some((element, start)) => match element_area(element) {
                Some(area) if !area.is_empty() => (*start, area),
                // Scrolled far out; an app may also report an empty frame then.
                Some(_) => return Place::Hidden,
                // An app that rebuilt its page drops the old elements.
                None => return Place::Gone,
            },
            None => match window_area(self.window) {
                Some(area) => (self.window_start, area),
                None => return Place::Gone,
            },
        };
        let (dx, dy) = (now.left - start.left, now.top - start.top);
        if window_at((self.point.0 + dx, self.point.1 + dy)) == Some(self.window) {
            Place::Seen(dx, dy)
        } else {
            Place::Hidden
        }
    }
}

/// The window at a point. The orb's window lies over everything and is there
/// while it takes clicks, but it covers nothing.
fn window_at((x, y): (i32, i32)) -> Option<HWND> {
    let root = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    if orb::is_orb_window(root) {
        return super::windows::open()
            .iter()
            .find(|window| !window.minimized && window.area.contains((x, y)))
            .map(|window| window.handle());
    }
    (!root.is_invalid()).then_some(root)
}

fn window_area(window: HWND) -> Option<Area> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some(Area::from_rect(rect))
}

fn element_area(element: &IUIAutomationElement) -> Option<Area> {
    let rect = unsafe { element.CurrentBoundingRectangle() }.ok()?;
    Some(Area::from_rect(rect))
}
