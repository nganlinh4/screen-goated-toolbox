//! Changing a window: bring it up, maximize, minimize, restore, close, place it.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsHungAppWindow, IsIconic, IsZoomed, PostMessageW, SW_MAXIMIZE, SW_MINIMIZE,
    SW_RESTORE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindowAsync,
    WM_CLOSE,
};

use super::reins::Reins;
use super::{Trouble, answer};
use crate::overlay::computer_control::eyes::{
    Area, Window, front, screen_in_use, screen_with, screen_work_area,
};

const VERIFY_WITHIN: Duration = Duration::from_millis(600);
const LOOK_AGAIN: Duration = Duration::from_millis(25);
/// Windows scales the invisible edges, which may be a pixel off.
const NEARLY: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Focus,
    Maximize,
    Minimize,
    Restore,
    Close,
}

impl Change {
    pub(super) fn called(asked: &str) -> Option<Self> {
        Some(match asked.to_lowercase().as_str() {
            "focus" | "front" | "foreground" | "activate" => Self::Focus,
            "maximize" | "maximized" => Self::Maximize,
            "minimize" | "minimized" => Self::Minimize,
            "restore" | "restored" | "normal" => Self::Restore,
            "close" => Self::Close,
            _ => return None,
        })
    }
}

fn handle_of(window: &Window) -> HWND {
    HWND(window.handle_raw() as *mut _)
}

/// Why a window cannot be worked with at all.
fn refusal(window: &Window) -> Option<String> {
    let title = &window.title;
    if window.is_out_of_reach() {
        return Some(format!(
            "{title:?} runs with administrator rights; Windows blocks controlling it"
        ));
    }
    // A window that hangs answers nothing, and waiting for it would stop the
    // hands as well.
    let is_hung = unsafe { IsHungAppWindow(handle_of(window)) }.as_bool();
    is_hung.then(|| format!("{title:?} does not respond at the moment; nothing was changed"))
}

/// Returns once the window is as it was wanted, or says why it is not.
pub(super) fn change(window: &Window, change: Change, reins: &Reins) -> Result<(), String> {
    // Closing one that hangs still makes sense.
    if let Some(why) = refusal(window)
        && (change != Change::Close || window.is_out_of_reach())
    {
        return Err(why);
    }
    let (handle, title) = (handle_of(window), &window.title);
    let is_minimized = || unsafe { IsIconic(handle) }.as_bool();
    let is_maximized = || unsafe { IsZoomed(handle) }.as_bool();
    let show = |how| {
        let _ = unsafe { ShowWindowAsync(handle, how) };
    };
    match change {
        Change::Focus => match window.bring_to_front() {
            true => Ok(()),
            false => Err(format!("Windows refused to bring {title:?} to the front")),
        },
        Change::Maximize => {
            show(SW_MAXIMIZE);
            let _ = window.bring_to_front();
            match comes_true(reins, is_maximized) {
                true => Ok(()),
                false => Err(format!("{title:?} did not become maximized")),
            }
        }
        Change::Minimize => {
            show(SW_MINIMIZE);
            match comes_true(reins, is_minimized) {
                true => Ok(()),
                false => Err(format!("{title:?} did not become minimized")),
            }
        }
        Change::Restore => {
            if is_minimized() || is_maximized() {
                show(SW_RESTORE);
            }
            let is_normal = comes_true(reins, || !is_minimized());
            let _ = window.bring_to_front();
            match is_normal {
                true => Ok(()),
                false => Err(format!("{title:?} stayed minimized")),
            }
        }
        Change::Close => {
            unsafe { PostMessageW(Some(handle), WM_CLOSE, WPARAM(0), LPARAM(0)) }
                .map_err(|_| format!("{title:?} takes no request to close"))?;
            match comes_true(reins, || window.is_gone()) {
                true => Ok(()),
                false => Err(format!(
                    "{title:?} is still open; it may ask whether to save something"
                )),
            }
        }
    }
}

/// Put the edges that can be seen exactly there. A window does it in its own
/// time, so that one which hangs does not stop the hands.
pub(super) fn place(window: &Window, target: Area, reins: &Reins) -> Result<(), String> {
    if let Some(why) = refusal(window) {
        return Err(why);
    }
    let handle = handle_of(window);
    let is_free = || unsafe { !IsIconic(handle).as_bool() && !IsZoomed(handle).as_bool() };
    if !is_free() {
        let _ = unsafe { ShowWindowAsync(handle, SW_RESTORE) };
        comes_true(reins, is_free);
    }
    let whole = with_hidden_edges(handle, window, target);
    unsafe {
        SetWindowPos(
            handle,
            None,
            whole.left,
            whole.top,
            whole.width,
            whole.height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
    }
    .map_err(|error| format!("Windows refused to move {:?}: {error}", window.title))?;
    if comes_true(reins, || {
        area_now(window).is_some_and(|now| is_near(now, target))
    }) {
        return Ok(());
    }
    // Many windows have a smallest size, or a will of their own.
    let now = area_now(window).unwrap_or(window.area);
    Err(format!(
        "{:?} did not take that place exactly: it is {}x{} pixels at {},{} now",
        window.title, now.width, now.height, now.left, now.top
    ))
}

/// The edges by which a window is resized lie outside of what can be seen.
fn with_hidden_edges(handle: HWND, window: &Window, target: Area) -> Area {
    let mut outer = RECT::default();
    let seen = area_now(window).unwrap_or(window.area);
    if unsafe { GetWindowRect(handle, &mut outer) }.is_err() {
        return target;
    }
    let (left, top) = (seen.left - outer.left, seen.top - outer.top);
    Area {
        left: target.left - left,
        top: target.top - top,
        width: target.width + (outer.right - outer.left - seen.width),
        height: target.height + (outer.bottom - outer.top - seen.height),
    }
}

fn area_now(window: &Window) -> Option<Area> {
    window.area_now()
}

fn is_near(one: Area, other: Area) -> bool {
    let sides = |area: Area| [area.left, area.top, area.width, area.height];
    let pairs = sides(one).into_iter().zip(sides(other));
    pairs.into_iter().all(|(a, b)| (a - b).abs() <= NEARLY)
}

/// A change to the window in front, for the actions of the system.
pub(super) fn change_front(what: Change, reins: &Reins) -> (Value, bool) {
    with_front(reins, |window| change(window, what, reins))
}

/// Give the window in front one half of its screen.
pub(super) fn snap_front(half: &str, reins: &Reins) -> (Value, bool) {
    with_front(reins, |window| {
        place(window, part_of_screen(window, half)?, reins)
    })
}

fn with_front(reins: &Reins, go: impl FnOnce(&Window) -> Result<(), String>) -> (Value, bool) {
    if let Err(why) = reins.check() {
        return (answer(0, 1, &[], Some(&Trouble::Stopped(why))), false);
    }
    let Some(window) = front() else {
        let problem = "no window is in front";
        return (json!({ "status": "problem", "problem": problem }), false);
    };
    let done = go(&window);
    sgt_control_core::trace_event!("event=window_end ok={}", done.is_ok());
    match done {
        Ok(()) => (json!({ "status": "done", "window": window.title }), true),
        Err(problem) => (json!({ "status": "problem", "problem": problem }), true),
    }
}

/// The place of a part of the screen that a window is on, by what people call it.
pub(super) fn part_of_screen(window: &Window, part: &str) -> Result<Area, String> {
    let screen = screen_with(window.area).or_else(|| screen_in_use().ok());
    let work = screen_work_area(screen.ok_or("no monitor is available")?);
    part_of(work, part).ok_or_else(|| {
        format!(
            "there is no place {part:?}; use left, right, top, bottom, two of them such as \
             \"top left\", or full"
        )
    })
}

fn part_of(mut area: Area, part: &str) -> Option<Area> {
    let mut words = part.to_lowercase();
    let mut says = |word: &str| {
        let is_said = words.contains(word);
        words = words.replace(word, "");
        is_said
    };
    let is_full = says("full");
    let sides = [says("left"), says("right"), says("top"), says("bottom")];
    let rest = words.replace("half", "");
    let is_known = !rest.contains(char::is_alphanumeric);
    let [left, right, top, bottom] = sides;
    if !is_known || (left && right) || (top && bottom) || is_full == sides.contains(&true) {
        return None;
    }
    let (half_width, half_height) = (area.width / 2, area.height / 2);
    if right {
        area.left += half_width;
        area.width -= half_width;
    } else if left {
        area.width = half_width;
    }
    if bottom {
        area.top += half_height;
        area.height -= half_height;
    } else if top {
        area.height = half_height;
    }
    Some(area)
}

fn comes_true(reins: &Reins, mut check: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < VERIFY_WITHIN {
        if check() {
            return true;
        }
        if reins.pause(LOOK_AGAIN).is_err() {
            break;
        }
    }
    check()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_is_known_by_what_people_call_it() {
        assert_eq!(Change::called("Maximized"), Some(Change::Maximize));
        assert_eq!(Change::called("normal"), Some(Change::Restore));
        assert_eq!(Change::called("hide"), None);
    }

    #[test]
    fn the_parts_of_a_screen_fill_it() {
        let work = Area {
            left: 100,
            top: 0,
            width: 1921,
            height: 1041,
        };
        let of = |part: &str| part_of(work, part).unwrap();
        let (left, right) = (of("left"), of("Right half"));
        assert_eq!((left.left, left.width), (100, 960));
        assert_eq!((right.left, right.width), (1060, 961));
        assert_eq!((left.height, right.height), (1041, 1041));
        let corner = of("bottom-left");
        assert_eq!((corner.left, corner.top), (100, 520));
        assert_eq!((corner.width, corner.height), (960, 521));
        assert_eq!((of("topright").left, of("topright").height), (1060, 520));
        assert_eq!(of("full"), work);
        for unclear in ["", "left right", "third", "full left", "half"] {
            assert_eq!(part_of(work, unclear), None, "{unclear}");
        }
        assert!(is_near(left, Area { top: 2, ..left }));
        assert!(!is_near(left, Area { top: 3, ..left }));
    }
}
