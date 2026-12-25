//! Messages from the page:
//! - `touch` — where buttons and drawings are (see `touch.rs`);
//! - `orbMoved` — the user dragged the orb; the new placement is remembered;
//! - `orbReady` — first-paint readiness, so `show_orb` reveals the window without a white flash;
//! - the typing box opening, closing, and submitting;
//! - everything else is a button of the stage and goes to `stage::pressed`.

use std::sync::atomic::Ordering;

use serde_json::Value;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, ICoreWebView2Controller,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};
use windows::core::Interface;

use super::super::{session, stage};
use super::{ORB_COMP, ORB_PREV_FG, ORB_TEXT_MODE, note_page_ready, placement, touch};

pub(super) fn handle_orb_ipc(hwnd: HWND, body: &str) {
    let Ok(message) = serde_json::from_str::<Value>(body) else {
        return;
    };
    let number = |field: &str| message.get(field).and_then(Value::as_f64);
    match message.get("type").and_then(Value::as_str).unwrap_or("") {
        "touch" => touch::update(&message),
        "orbMoved" => {
            if let (Some(cx), Some(cy)) = (number("cxFrac"), number("cyFrac")) {
                placement::moved_by_user(cx, cy);
            }
        }
        "orbReady" => note_page_ready(hwnd),
        "openCommand" => begin_text_mode(hwnd),
        "closeCommand" => end_text_mode(hwnd),
        "command" => {
            if let Some(text) = message.get("text").and_then(Value::as_str) {
                session::submit_typed(text);
            }
        }
        // For the Android host, which clips its window; this one is not clipped.
        "orbRegion" | "orbEmpty" | "orbDrag" => {}
        kind => stage::pressed(kind, &message),
    }
}

/// Open the command box: remember the focused window, make the orb briefly activatable, and move
/// keyboard focus into the WebView so the `<input>` receives keys. REAL focus is required for IME
/// (a key hook can't compose Korean/Vietnamese). Runs on the orb thread (the IPC callback), so it
/// drives the window + composition controller directly.
pub(super) fn begin_text_mode(hwnd: HWND) {
    unsafe {
        ORB_PREV_FG.store(GetForegroundWindow().0 as isize, Ordering::SeqCst);
        crate::overlay::shell_policy::set_noactivate(hwnd, false);
        ORB_TEXT_MODE.store(true, Ordering::SeqCst);
        let _ = SetForegroundWindow(hwnd);
        ORB_COMP.with(|c| {
            if let Some(comp) = c.borrow().as_ref()
                && let Ok(ctl) = comp.cast::<ICoreWebView2Controller>()
            {
                let _ = ctl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        });
    }
}

/// Close the command box: restore `WS_EX_NOACTIVATE` (non-stealing again) and hand focus back to
/// whoever had it. Idempotent — losing focus and the Esc/Enter IPC can both fire.
pub(super) fn end_text_mode(hwnd: HWND) {
    if !ORB_TEXT_MODE.swap(false, Ordering::SeqCst) {
        return;
    }
    unsafe {
        crate::overlay::shell_policy::set_noactivate(hwnd, true);
        let prev = ORB_PREV_FG.swap(0, Ordering::SeqCst);
        if prev != 0 && prev != hwnd.0 as isize && GetForegroundWindow() == hwnd {
            let h = HWND(prev as *mut std::ffi::c_void);
            if IsWindow(Some(h)).as_bool() {
                let _ = SetForegroundWindow(h);
            }
        }
    }
}

/// The user went to another window: close the command box and leave them there.
pub(super) fn leave_text_mode(hwnd: HWND) {
    ORB_PREV_FG.store(0, Ordering::SeqCst);
    end_text_mode(hwnd);
}

/// Clear process-wide text-mode flags when the orb host thread exits or panics
/// so a recreated host always begins in non-activating mode.
pub(super) fn reset_text_mode_state() {
    ORB_TEXT_MODE.store(false, Ordering::SeqCst);
    ORB_PREV_FG.store(0, Ordering::SeqCst);
}
