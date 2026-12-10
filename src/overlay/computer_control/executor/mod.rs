//! Native Windows action executor for Computer Control: turns the model's tool
//! calls (`click`/`type_text`/`key_combination`/`scroll`/`drag`/…) into real
//! `SendInput` mouse/keyboard events.
//!
//! Coordinate space: the model targets the PIXEL SPACE OF THE FRAME IT WAS SHOWN
//! (verified by the probe), reported on a 0-1000 grid; the helpers here map that to
//! the 0..65535 virtual-desktop space used by `MOUSEEVENTF_ABSOLUTE |
//! MOUSEEVENTF_VIRTUALDESK`. The action handlers live in the `mouse` / `keyboard` /
//! `shell` submodules; this module holds the dispatch, the coordinate math, and the
//! raw `SendInput` builders they share.

use std::cell::RefCell;
use std::sync::atomic::AtomicBool;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, MapVirtualKeyW, VIRTUAL_KEY, VK_LBUTTON, VK_MBUTTON,
    VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

use super::human_input::{self, HumanProfile, Outcome};
use crate::overlay::utils::mouse_buttons;

mod input;
mod job_cancellation;
mod keyboard;
mod mouse;
mod shell;
mod target;
mod text_file;
pub(super) use shell::scope_context as command_scope_context;
pub(super) use text_file::transaction as file_transaction;
pub(super) use text_file::with_stable_file;

pub(super) fn request_job_cancel(cancel: &AtomicBool) {
    job_cancellation::request_cancel(cancel);
}

pub(super) fn with_job_admission<T>(
    cancel: Option<&AtomicBool>,
    finish: impl FnOnce() -> T,
) -> Option<T> {
    job_cancellation::admit_unless_cancelled(cancel, finish)
}

/// Whether THIS process is running elevated (full administrator). The agent is told its privilege
/// level each session so it knows what it can do directly vs. when to relaunch a command via UAC.
pub(super) fn is_elevated() -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let Some(_token_guard) = crate::win_raii::own_handle(token) else {
            return false;
        };
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut std::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        )
        .is_ok();
        ok && elevation.TokenIsElevated != 0
    }
}

/// Map a 0..1000 normalized model coordinate to the 0..65535 virtual-desktop
/// absolute space used by `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`.
/// The model reports points on a 0-1000 grid over the screenshot (verified by
/// the coord-test harness) — independent of the frame's pixel size.
fn norm_to_absolute(x: f64, y: f64) -> (i32, i32) {
    let nx = (x / 1000.0 * 65535.0).round().clamp(0.0, 65535.0) as i32;
    let ny = (y / 1000.0 * 65535.0).round().clamp(0.0, 65535.0) as i32;
    (nx, ny)
}

/// Dispatch one tool call to a real OS action. `profile` selects humanization
/// (instant by default); `cancel` lets a cancellation abort mid-action — it is
/// polled between micro-steps (every cursor segment / keystroke). Returns a JSON
/// result suitable for the `toolResponse`; never panics on bad args.
pub fn execute_ex(name: &str, args: &Value, profile: &HumanProfile, cancel: &AtomicBool) -> Value {
    input::begin_action();
    let result: Result<Value> = match name {
        "click" => mouse::click(args, 1, profile, cancel),
        "double_click" => mouse::click(args, 2, profile, cancel),
        "drag" => mouse::drag(args, profile, cancel),
        "scroll" => mouse::scroll(args, profile, cancel),
        "type_text" => keyboard::type_text(args, profile, cancel),
        "key_combination" => keyboard::key_combination(args, cancel),
        "open_url" => shell::open_url(args),
        "launch_app" => shell::launch_app(args),
        "run_command" => shell::run_command(args, cancel),
        "read_text_file" => Ok(text_file::read_text_file(args)),
        "edit_text_file" => Ok(text_file::edit_text_file(args)),
        "edit_text_file_structure" => Ok(text_file::edit_text_file_structure(args)),
        "click_here" => mouse::click_here(args, cancel),
        "point" => mouse::point(args, profile, cancel),
        other => Err(anyhow!("unknown action: {other}")),
    };
    action_receipt(result, input::finish_action())
}

fn action_receipt(result: Result<Value>, telemetry: Option<Value>) -> Value {
    let mut value = match result {
        Ok(v) => v,
        Err(e) => {
            let mut value = if let Some(error) = e.downcast_ref::<input::SendInputError>() {
                json!({
                    "ok": false,
                    "status": error.status(),
                    "error": error.to_string(),
                    // Replaying a partially accepted click/chord/type batch can
                    // duplicate the prefix that already reached the desktop.
                    "retryable": false,
                })
            } else {
                json!({"ok": false, "error": format!("{e:#}")})
            };
            if let Some(progress) = e.downcast_ref::<keyboard::TypingProgress>() {
                value["started_utf16_units"] = json!(progress.started_units);
                value["typed_partial"] = json!(
                    progress.started_units > 0 && progress.started_units < progress.total_units
                );
            }
            value
        }
    };
    if let Some(telemetry) = telemetry
        && let Some(object) = value.as_object_mut()
    {
        let inserted = telemetry
            .get("inserted")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cleanup_inserted = telemetry
            .pointer("/cleanup/inserted")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if object.get("ok").and_then(Value::as_bool) == Some(false)
            && (inserted > 0 || cleanup_inserted > 0)
        {
            object.insert("effect_may_have_occurred".to_string(), json!(true));
            object.insert("retryable".to_string(), json!(false));
            if inserted > 0
                && object.get("status").and_then(Value::as_str) == Some("input_injection_failed")
            {
                object.insert("status".to_string(), json!("input_injection_partial"));
            }
        }
        object.insert("input_injection".to_string(), telemetry);
    }
    value
}

pub(in crate::overlay::computer_control) fn commit_text_file_structure(args: &Value) -> Value {
    text_file::commit_text_file_structure(args)
}

fn verify_expected_input_target(args: &Value) -> Result<()> {
    target::verify_window(args)
}

fn verify_expected_pointer_target(args: &Value, point: (i32, i32)) -> Result<()> {
    target::verify_pointer(args, point)
}

pub(super) fn verify_expected_keyboard_target(args: &Value) -> Result<()> {
    target::verify_keyboard(args)
}

/// Input receipts may be returned directly by the native executor or nested by
/// higher-level pointer tools. Consumers must use one canonical lookup so a
/// successful injection cannot disappear from telemetry after wrapping.
pub(super) fn input_injection(value: &Value) -> Option<&Value> {
    if let Some(injection) = value.get("input_injection") {
        return Some(injection);
    }
    match value {
        Value::Object(fields) => fields.values().find_map(input_injection),
        Value::Array(items) => items.iter().find_map(input_injection),
        _ => None,
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::*;

    #[test]
    fn cumulative_input_failure_and_target_drift_report_prior_effects() {
        let telemetry = json!({"requested": 5, "inserted": 4, "fully_inserted": false});
        let error = anyhow::Error::new(input::SendInputError {
            requested: 1,
            inserted: 0,
            last_error: 5,
        })
        .context(keyboard::TypingProgress {
            started_units: 2,
            total_units: 5,
        });
        let failed = action_receipt(Err(error), Some(telemetry.clone()));
        assert_eq!(failed["status"], "input_injection_partial");
        assert_eq!(failed["effect_may_have_occurred"], true);
        assert_eq!(failed["typed_partial"], true);
        assert_eq!(failed["started_utf16_units"], 2);
        assert_eq!(failed["retryable"], false);

        let drift = anyhow!("focus changed").context(keyboard::TypingProgress {
            started_units: 2,
            total_units: 5,
        });
        let failed = action_receipt(Err(drift), Some(telemetry));
        assert_eq!(failed["effect_may_have_occurred"], true);
        assert_eq!(failed["typed_partial"], true);
        assert!(failed["error"].as_str().unwrap().contains("focus changed"));
    }

    #[test]
    fn no_insertions_do_not_claim_an_input_effect() {
        let error = anyhow::Error::new(input::SendInputError {
            requested: 1,
            inserted: 0,
            last_error: 5,
        });
        let result = action_receipt(
            Err(error),
            Some(json!({"requested": 1, "inserted": 0, "fully_inserted": false})),
        );
        assert_eq!(result["status"], "input_injection_failed");
        assert!(result.get("effect_may_have_occurred").is_none());
    }

    #[test]
    fn finds_direct_and_wrapped_input_receipts() {
        let direct = json!({"input_injection": {"fully_inserted": true}});
        let wrapped = json!({"input_result": {"input_injection": {"fully_inserted": true}}});
        let controller = json!({"execution": {"typed": wrapped.clone()}});
        let batch = json!({"receipts": [{"execution": controller.clone()}]});
        assert_eq!(
            input_injection(&direct).and_then(|v| v.get("fully_inserted")),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            input_injection(&wrapped).and_then(|v| v.get("fully_inserted")),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            input_injection(&controller).and_then(|v| v.get("fully_inserted")),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            input_injection(&batch).and_then(|v| v.get("fully_inserted")),
            Some(&Value::Bool(true))
        );
    }
}

// --- screen/coordinate helpers for humanized motion ---

fn virtual_desktop() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// 0-1000 normalized -> absolute screen pixel.
fn norm_to_screen(x: f64, y: f64) -> (i32, i32) {
    let (vx, vy, vw, vh) = virtual_desktop();
    (
        vx + (x / 1000.0 * vw as f64).round() as i32,
        vy + (y / 1000.0 * vh as f64).round() as i32,
    )
}

/// Absolute screen pixel -> 0..1000 normalized (the space `click`/`scroll`/`drag`
/// take). Inverse of `norm_to_screen`; lets Brain-side screen px feed those tools.
pub(super) fn screen_to_norm(sx: i32, sy: i32) -> (f64, f64) {
    let (vx, vy, vw, vh) = virtual_desktop();
    (
        (sx - vx) as f64 / vw.max(1) as f64 * 1000.0,
        (sy - vy) as f64 / vh.max(1) as f64 * 1000.0,
    )
}

/// Absolute screen pixel -> 0..65535 virtual-desktop space (for `SendInput`).
fn screen_to_abs(sx: i32, sy: i32) -> (i32, i32) {
    let (vx, vy, vw, vh) = virtual_desktop();
    let nx = ((sx - vx) as f64 / vw.max(1) as f64 * 65535.0)
        .round()
        .clamp(0.0, 65535.0) as i32;
    let ny = ((sy - vy) as f64 / vh.max(1) as f64 * 65535.0)
        .round()
        .clamp(0.0, 65535.0) as i32;
    (nx, ny)
}

fn cursor_pos() -> (f64, f64) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x as f64, p.y as f64)
}

/// Move to a 0-1000 point: a humanized path when the profile asks, else instant.
/// Returns `Aborted` if `cancel` tripped mid-move.
pub(super) fn move_humanized(
    x: f64,
    y: f64,
    target_w: f64,
    profile: &HumanProfile,
    cancel: &AtomicBool,
) -> Result<Outcome> {
    let (sx, sy) = norm_to_screen(x, y);
    // Slide the orb out of the way if it sits where we're about to act. It's capture-excluded, so the
    // agent can't see it — but a synthetic click would still land on it. No-op unless the orb is up.
    super::orb::avoid_point(sx, sy);

    if profile.humanized() {
        let from = cursor_pos();
        let failure = RefCell::new(None);
        let outcome = human_input::human_move(
            from,
            (sx as f64, sy as f64),
            target_w,
            profile,
            cancel,
            &|px, py| {
                if failure.borrow().is_some() {
                    return;
                }
                let (ax, ay) = screen_to_abs(px, py);
                if let Err(error) = move_abs(ax, ay) {
                    *failure.borrow_mut() = Some(error);
                }
            },
        );
        if let Some(error) = failure.into_inner() {
            Err(error.into())
        } else {
            Ok(outcome)
        }
    } else {
        let (nx, ny) = norm_to_absolute(x, y);
        move_abs(nx, ny)?;
        Ok(Outcome::Done)
    }
}

pub(super) fn aborted() -> Value {
    json!({"ok": false, "status": "aborted_by_user"})
}

fn xy(args: &Value) -> Result<(f64, f64)> {
    let x = args
        .get("x")
        .and_then(Value::as_f64)
        .ok_or_else(|| anyhow!("missing x"))?;
    let y = args
        .get("y")
        .and_then(Value::as_f64)
        .ok_or_else(|| anyhow!("missing y"))?;
    Ok((x, y))
}

/// Down/up flags that press the tool's logical `button` under the current
/// system button setting.
fn button_flags(button: Option<&str>) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    physical_button_flags(mouse_buttons::physical_button(logical_button(button)))
}

/// Tool calls name logical buttons: "left" (the default) is the primary button.
fn logical_button(button: Option<&str>) -> VIRTUAL_KEY {
    match button.unwrap_or("left") {
        "middle" => VK_MBUTTON,
        "right" => VK_RBUTTON,
        _ => VK_LBUTTON,
    }
}

/// `SendInput` button flags name the physical button.
fn physical_button_flags(physical: VIRTUAL_KEY) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match physical {
        VK_MBUTTON => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        VK_RBUTTON => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    }
}

// --- raw SendInput helpers (shared by the action submodules via `super::`) ---

fn send(inputs: &[INPUT]) -> std::result::Result<(), input::SendInputError> {
    input::send(inputs)
}

fn release(inputs: &[INPUT]) -> std::result::Result<(), input::SendInputError> {
    input::release(inputs)
}

fn move_abs(nx: i32, ny: i32) -> std::result::Result<(), input::SendInputError> {
    send(&[mouse_input(
        nx,
        ny,
        0,
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    )])
}

fn mouse_input(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                // mouseData is u32; wheel deltas are signed and wrap correctly.
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn key_unicode(scan: u16, up: bool) -> INPUT {
    let flags = if up {
        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
    } else {
        KEYEVENTF_UNICODE
    };
    keybd(VIRTUAL_KEY(0), scan, flags)
}

/// Build a virtual-key event WITH its hardware scan code. A real keypress carries
/// the scan code, which browsers turn into `KeyboardEvent.code` ("KeyW",
/// "ArrowDown") — games that read `.code` ignore a scan-codeless synthetic key.
/// Setting both wVk and wScan makes the injected key indistinguishable from a
/// physical one. Extended keys (arrows, nav cluster) need the EXTENDEDKEY flag.
fn key_vk(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let mut flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    if keyboard::key_tokens::is_extended_key(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    keybd(vk, scan, flags)
}

fn keybd(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_mouse_buttons_follow_swapped_system_setting() {
        let left = (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP);
        let right = (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP);
        let middle = (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP);
        let button_flags_for = |button, swapped| {
            physical_button_flags(mouse_buttons::physical_button_vk(
                logical_button(button),
                swapped,
            ))
        };

        for (swapped, primary, secondary) in [(false, left, right), (true, right, left)] {
            assert_eq!(button_flags_for(None, swapped), primary);
            assert_eq!(button_flags_for(Some("left"), swapped), primary);
            assert_eq!(button_flags_for(Some("right"), swapped), secondary);
            assert_eq!(button_flags_for(Some("middle"), swapped), middle);
            assert_eq!(button_flags_for(Some("unknown"), swapped), primary);
        }
    }

    #[test]
    fn maps_0_1000_to_normalized_absolute() {
        assert_eq!(norm_to_absolute(0.0, 0.0), (0, 0));
        assert_eq!(norm_to_absolute(1000.0, 1000.0), (65535, 65535));
        // Centre (500,500) maps to ~half of 65535.
        let (cx, cy) = norm_to_absolute(500.0, 500.0);
        assert!((cx - 32767).abs() <= 1);
        assert!((cy - 32767).abs() <= 1);
    }

    #[test]
    fn out_of_range_coords_clamp() {
        assert_eq!(norm_to_absolute(-50.0, 9999.0), (0, 65535));
    }
}
