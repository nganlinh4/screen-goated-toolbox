//! Direct native Win32 window control (list, focus, maximize, minimize,
//! restore, close, snap_left, snap_right, move_resize).

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsHungAppWindow, IsIconic, IsZoomed, PostMessageW, SW_MAXIMIZE, SW_MINIMIZE,
    SW_RESTORE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindowAsync,
    WM_CLOSE,
};

use super::reins::Reins;
use super::titles::matches_title;
use super::{Trouble, answer};
use crate::overlay::computer_control::eyes::{Area, Screen, Window, front, plain, titled};
use crate::overlay::computer_control::judge::{Evidence, Judge};
use crate::overlay::computer_control::trace;

const RESOLVE_WITHIN: Duration = Duration::from_millis(1500);
const RESOLVE_FROM: f64 = 0.75;
const VERIFY_WITHIN: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, PartialEq)]
pub(in crate::overlay::computer_control) enum WindowAction {
    List,
    Focus,
    Maximize,
    Minimize,
    Restore,
    Close,
    SnapLeft,
    SnapRight,
    MoveResize {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::overlay::computer_control) struct Request {
    pub action: WindowAction,
    pub title: Option<String>,
}

pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Request, String> {
    let kind = args["action"]
        .as_str()
        .ok_or_else(|| "action is missing".to_string())?;
    let title = args
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let action = match kind {
        "list" => WindowAction::List,
        "focus" => {
            if title.is_none() {
                return Err("focus requires title".into());
            }
            WindowAction::Focus
        }
        "maximize" => WindowAction::Maximize,
        "minimize" => WindowAction::Minimize,
        "restore" => WindowAction::Restore,
        "close" => WindowAction::Close,
        "snap_left" => WindowAction::SnapLeft,
        "snap_right" => WindowAction::SnapRight,
        "move_resize" => {
            let num = |field: &str| {
                args.get(field)
                    .and_then(Value::as_f64)
                    .ok_or_else(|| format!("move_resize requires {field}"))
            };
            let (x, y, width, height) = (num("x")?, num("y")?, num("width")?, num("height")?);
            if !(0.0..=1000.0).contains(&x)
                || !(0.0..=1000.0).contains(&y)
                || !(1.0..=1000.0).contains(&width)
                || !(1.0..=1000.0).contains(&height)
            {
                return Err("x, y must be 0..1000 and width, height must be 1..1000".into());
            }
            WindowAction::MoveResize {
                x,
                y,
                width,
                height,
            }
        }
        other => return Err(format!("{other:?} is not a window action")),
    };
    Ok(Request { action, title })
}

/// Returns `(response_json, needs_fresh_view)`.
pub(super) fn execute(request: &Request, judge: &Judge, reins: &Reins) -> (Value, bool) {
    if let Err(why) = reins.check() {
        return (answer(0, 1, &[], Some(&Trouble::Stopped(why))), false);
    }
    if matches!(request.action, WindowAction::List) {
        return (list_windows(), false);
    }
    let window = match resolve_window(request.title.as_deref(), judge) {
        Ok(win) => win,
        Err(problem) => {
            trace::event!("event=window_failed reason=resolve");
            return (json!({ "status": "problem", "problem": problem }), false);
        }
    };
    if window.is_out_of_reach() {
        return (
            json!({
                "status": "problem",
                "problem": format!("{:?} runs with administrator rights; Windows blocks controlling it", window.title),
            }),
            false,
        );
    }
    let hwnd = HWND(window.handle_raw() as *mut _);
    // A window that hangs answers nothing, and waiting for it would stop the
    // hands as well. Only closing it still makes sense.
    if request.action != WindowAction::Close && unsafe { IsHungAppWindow(hwnd) }.as_bool() {
        trace::event!("event=window_failed reason=hung");
        return (
            json!({
                "status": "problem",
                "problem": format!("{:?} does not respond at the moment; nothing was changed", window.title),
            }),
            false,
        );
    }
    let outcome = match request.action {
        WindowAction::List => unreachable!("handled above"),
        WindowAction::Focus => {
            if window.bring_to_front() {
                Ok(format!("Focused {:?}.", window.title))
            } else {
                Err("Windows refused bringing that window forward".to_string())
            }
        }
        WindowAction::Maximize => {
            let _ = unsafe { ShowWindowAsync(hwnd, SW_MAXIMIZE) };
            let _ = window.bring_to_front();
            let zoomed = wait_condition(reins, || unsafe { IsZoomed(hwnd).as_bool() });
            Ok(if zoomed {
                format!("Maximized {:?}.", window.title)
            } else {
                format!("Requested maximize on {:?}.", window.title)
            })
        }
        WindowAction::Minimize => {
            let _ = unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) };
            let iconic = wait_condition(reins, || unsafe { IsIconic(hwnd).as_bool() });
            Ok(if iconic {
                format!("Minimized {:?}.", window.title)
            } else {
                format!("Requested minimize on {:?}.", window.title)
            })
        }
        WindowAction::Restore => {
            let was_minimized = window.minimized;
            let _ = unsafe { ShowWindowAsync(hwnd, SW_RESTORE) };
            let restored = wait_condition(reins, || match was_minimized {
                true => !unsafe { IsIconic(hwnd) }.as_bool(),
                false => !unsafe { IsZoomed(hwnd) }.as_bool(),
            });
            let _ = window.bring_to_front();
            Ok(if restored {
                format!("Restored {:?}.", window.title)
            } else {
                format!("Requested restore on {:?}.", window.title)
            })
        }
        WindowAction::Close => {
            let posted = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            if posted.is_err() {
                Err(format!("could not send close to {:?}", window.title))
            } else {
                let gone = wait_condition(reins, || window.is_gone());
                Ok(if gone {
                    format!("Closed {:?}.", window.title)
                } else {
                    format!(
                        "Sent close to {:?}; it may still be open or showing a save prompt.",
                        window.title
                    )
                })
            }
        }
        WindowAction::SnapLeft => snap_window(&window, hwnd, true, reins),
        WindowAction::SnapRight => snap_window(&window, hwnd, false, reins),
        WindowAction::MoveResize {
            x,
            y,
            width,
            height,
        } => move_resize_window(&window, hwnd, (x, y), (width, height), reins),
    };
    match outcome {
        Ok(note) => {
            trace::event!("event=window_end status=done");
            (
                json!({
                    "status": "done",
                    "window": window.title,
                    "note": note,
                }),
                true,
            )
        }
        Err(problem) => {
            trace::event!("event=window_end status=problem");
            (json!({ "status": "problem", "problem": problem }), false)
        }
    }
}

/// Convenience entry point for `hands/system.rs` catalog actions on the foreground window.
pub(super) fn control_front(action: WindowAction, judge: &Judge, reins: &Reins) -> (Value, bool) {
    execute(
        &Request {
            action,
            title: None,
        },
        judge,
        reins,
    )
}

fn list_windows() -> Value {
    let screen = Screen::in_use().ok();
    let items: Vec<Value> = titled()
        .into_iter()
        .take(40)
        .map(|w| {
            let hwnd = HWND(w.handle_raw() as *mut _);
            let maximized = unsafe { IsZoomed(hwnd).as_bool() };
            let exe = w.program().and_then(|p| {
                Path::new(&p)
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
            });
            let bounds = (!w.minimized).then_some(screen).flatten().map(|s| {
                let (l, t) = s.to_model((w.area.left, w.area.top));
                let (r, b) = s.to_model((w.area.left + w.area.width, w.area.top + w.area.height));
                [l, t, r, b]
            });
            json!({
                "title": w.title,
                "exe": exe,
                "front": w.is_in_front(),
                "minimized": w.minimized,
                "maximized": maximized,
                "bounds": bounds,
            })
        })
        .collect();
    json!({
        "status": "done",
        "count": items.len(),
        "windows": items,
    })
}

fn resolve_window(title: Option<&str>, judge: &Judge) -> Result<Window, String> {
    let Some(wanted) = title else {
        return front().ok_or_else(|| "no foreground window is available".to_string());
    };
    let all = titled();
    let mut matches: Vec<Window> = all
        .iter()
        .filter(|window| matches_title(&window.title, wanted))
        .cloned()
        .collect();
    let is_exact = |window: &Window| plain(&window.title) == plain(wanted);
    if let Some(at) = matches.iter().position(is_exact) {
        return Ok(matches.remove(at));
    }
    if matches.len() == 1 {
        return Ok(matches.remove(0));
    }
    let candidates = if matches.is_empty() { &all } else { &matches };
    let names: Vec<String> = candidates
        .iter()
        .take(40)
        .map(|w| w.title.clone())
        .collect();
    if !names.is_empty()
        && let Ok(Some((idx, conf))) = judge.choose(
            Evidence::default().text(&format!("Requested window: {wanted:?}")),
            "Which open window best matches the request?",
            &names,
            "None of these matches",
            RESOLVE_WITHIN,
        )
        && conf >= RESOLVE_FROM
    {
        return Ok(candidates[idx].clone());
    }
    if matches.len() > 1 {
        return Err(format!(
            "several windows match {wanted:?}; pass a more specific title"
        ));
    }
    Err(format!("no open window matches {wanted:?}"))
}

fn snap_window(window: &Window, hwnd: HWND, left: bool, reins: &Reins) -> Result<String, String> {
    let target = work_area_half(monitor_work_area(hwnd)?, left);
    let arrived = apply_rect(hwnd, target, reins)?;
    let _ = window.bring_to_front();
    let side = if left {
        "the left half"
    } else {
        "the right half"
    };
    Ok(what_came_of_it(window, hwnd, side, arrived))
}

fn move_resize_window(
    window: &Window,
    hwnd: HWND,
    (x, y): (f64, f64),
    (width, height): (f64, f64),
    reins: &Reins,
) -> Result<String, String> {
    let work = monitor_work_area(hwnd)?;
    let along = |share: f64, whole: i32| (share / 1000.0 * f64::from(whole)).round();
    let target = Area {
        left: work.left + along(x, work.width) as i32,
        top: work.top + along(y, work.height) as i32,
        width: along(width, work.width).max(100.0) as i32,
        height: along(height, work.height).max(100.0) as i32,
    };
    let arrived = apply_rect(hwnd, target, reins)?;
    let _ = window.bring_to_front();
    let place = "the given place and size";
    Ok(what_came_of_it(window, hwnd, place, arrived))
}

/// Many windows have a smallest size, or a will of their own.
fn what_came_of_it(window: &Window, hwnd: HWND, place: &str, arrived: bool) -> String {
    let title = &window.title;
    match window_area(hwnd).filter(|_| !arrived) {
        Some(area) => format!(
            "{title:?} did not take exactly {place}: it is {}x{} pixels at {},{} now.",
            area.width, area.height, area.left, area.top
        ),
        None => format!("{title:?} takes {place} now."),
    }
}

fn window_area(hwnd: HWND) -> Option<Area> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(Area {
        left: rect.left,
        top: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    })
}

/// Returns whether the window is at `target` then. The window does it in its
/// own time, so that one which hangs does not stop the hands.
fn apply_rect(hwnd: HWND, target: Area, reins: &Reins) -> Result<bool, String> {
    unsafe {
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        SetWindowPos(
            hwnd,
            None,
            target.left,
            target.top,
            target.width,
            target.height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
        .map_err(|e| format!("Windows refused moving/resizing that window: {e}"))?;
    }
    Ok(wait_condition(reins, || window_area(hwnd) == Some(target)))
}

fn monitor_work_area(hwnd: HWND) -> Result<Area, String> {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return Err("could not read monitor work area".into());
    }
    Ok(Area {
        left: info.rcWork.left,
        top: info.rcWork.top,
        width: info.rcWork.right - info.rcWork.left,
        height: info.rcWork.bottom - info.rcWork.top,
    })
}

fn work_area_half(work: Area, left: bool) -> Area {
    let half = work.width / 2;
    Area {
        left: if left { work.left } else { work.left + half },
        top: work.top,
        width: if left { half } else { work.width - half },
        height: work.height,
    }
}

fn wait_condition(reins: &Reins, mut check: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < VERIFY_WITHIN {
        if check() {
            return true;
        }
        if reins.pause(Duration::from_millis(25)).is_err() {
            return check();
        }
    }
    check()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_validates_window_actions_and_bounds() {
        assert_eq!(
            parse(&json!({"action": "maximize"})).unwrap().action,
            WindowAction::Maximize
        );
        assert!(parse(&json!({"action": "focus"})).is_err());
        assert!(
            parse(&json!({"action": "move_resize", "x": 0, "y": 0, "width": 500, "height": 1000}))
                .is_ok()
        );
        assert!(
            parse(&json!({"action": "move_resize", "x": 0, "y": 0, "width": 0, "height": 500}))
                .is_err()
        );
    }

    #[test]
    fn work_area_half_computes_left_and_right_halves() {
        let work = Area {
            left: 100,
            top: 0,
            width: 1920,
            height: 1040,
        };
        assert_eq!(
            work_area_half(work, true),
            Area {
                left: 100,
                top: 0,
                width: 960,
                height: 1040
            }
        );
        assert_eq!(
            work_area_half(work, false),
            Area {
                left: 1060,
                top: 0,
                width: 960,
                height: 1040
            }
        );
    }
}
