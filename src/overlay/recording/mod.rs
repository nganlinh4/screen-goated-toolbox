// --- RECORDING MODULE ---
// Audio recording overlay with WebView-based waveform visualization.

mod hint;
pub(crate) mod layout;
mod level_gate;
mod lifecycle;
mod messages;
mod state;
pub(crate) mod ui;
mod window;

use state::*;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// Re-export public items
pub use state::CURRENT_RMS;
pub(crate) use state::stop_if_current_recording;
pub(crate) use state::{
    close_if_current_recording, close_recording_session, mark_ready_if_current_recording,
    notify_if_current_recording, recording_session_id, set_initializing_if_current_recording,
    show_if_current_recording, update_viz_if_current_recording,
};

// --- PUBLIC API ---

pub fn is_recording_overlay_active() -> bool {
    RECORDING_STATE.load(Ordering::SeqCst) == 2
}

fn valid_recording_hwnd() -> Option<HWND> {
    let hwnd_val = RECORDING_HWND_VAL.load(Ordering::SeqCst);
    if hwnd_val == 0 {
        return None;
    }
    let hwnd = HWND(hwnd_val as *mut _);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            Some(hwnd)
        } else {
            RECORDING_HWND_VAL.store(0, Ordering::SeqCst);
            None
        }
    }
}

pub fn stop_recording_and_submit() {
    if is_recording_overlay_active() {
        let was_stopped = is_current_recording_stopped();

        // If already stopped (processing) or aborted, hitting this again should FORCE CLOSE
        if was_stopped {
            let session = cancel_recording_chain();
            if let (Some(hwnd), Some(session)) = (valid_recording_hwnd(), session) {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_APP_HIDE, WPARAM(session), LPARAM(0));
                }
            }
        } else {
            // First time: Just stop and let it process
            stop_current_recording();
            // Force update UI to "Processing"
            if let Some(hwnd) = valid_recording_hwnd() {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_APP_UPDATE_STATE, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

pub(crate) fn compositor_ready(session: usize) {
    if let Some(hwnd) = valid_recording_hwnd() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_REAL_SHOW, WPARAM(session), LPARAM(0));
        }
    }
}

pub(crate) fn compositor_toggle_pause(session: usize) {
    if is_recording_overlay_active() {
        toggle_recording_pause_id(session);
    }
}

pub(crate) fn compositor_cancel_session(session: usize) {
    if !is_recording_overlay_active() || !cancel_recording_id(session) {
        return;
    }
    if let Some(hwnd) = valid_recording_hwnd() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_HIDE, WPARAM(session), LPARAM(0));
        }
    }
}

pub(crate) fn compositor_cancel() {
    if !is_recording_overlay_active() {
        return;
    }
    if let Some(session) = cancel_recording_chain() {
        compositor_cancel_session(session);
    }
}

/// Starts recording for a preset. The first time, or if the controller was lost, a new
/// controller begins with this recording.
pub fn show_recording_overlay(preset_idx: usize) {
    if let Some(hwnd) = valid_recording_hwnd() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_SHOW, WPARAM(preset_idx), LPARAM(0));
        }
    } else {
        RECORDING_STATE.store(1, Ordering::SeqCst);
        crate::bg_thread::spawn(move || window::run_recording_controller(preset_idx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for_controller(present: bool) -> HWND {
        let started = Instant::now();
        while valid_recording_hwnd().is_some() != present {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        valid_recording_hwnd().unwrap_or_default()
    }

    #[test]
    fn a_lost_controller_is_replaced_by_the_next_recording() {
        // No preset has this index, so the requests arrive but no microphone opens.
        for _ in 0..2 {
            show_recording_overlay(usize::MAX);
            let controller = wait_for_controller(true);
            assert!(!is_recording_overlay_active());
            unsafe { PostMessageW(Some(controller), WM_USER_FULL_CLOSE, WPARAM(0), LPARAM(0)) }
                .unwrap();
            wait_for_controller(false);
        }
    }
}
