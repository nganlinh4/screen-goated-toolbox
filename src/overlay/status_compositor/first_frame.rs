//! Hold every native reveal until the browser has presented its scene.
//!
//! The gate closes again whenever the scene empties: the renderer sleeps then,
//! and its surface still holds whatever it drew last.

use super::protocol::RecordingScene;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
};

static PAINTED: AtomicBool = AtomicBool::new(false);
static REQUESTED: AtomicBool = AtomicBool::new(false);
static LATEST_REQUEST: AtomicU64 = AtomicU64::new(0);

pub(super) fn painted() -> bool {
    PAINTED.load(Ordering::SeqCst)
}

pub(super) fn request(has_content: bool) -> Option<u64> {
    if !has_content {
        PAINTED.store(false, Ordering::SeqCst);
        REQUESTED.store(false, Ordering::SeqCst);
        LATEST_REQUEST.fetch_add(1, Ordering::SeqCst);
        return None;
    }
    if painted() || REQUESTED.swap(true, Ordering::SeqCst) {
        return None;
    }
    Some(LATEST_REQUEST.fetch_add(1, Ordering::SeqCst) + 1)
}

pub(super) fn retry() {
    REQUESTED.store(false, Ordering::SeqCst);
}

pub(super) fn acknowledge(request: u64) -> bool {
    if request != LATEST_REQUEST.load(Ordering::SeqCst) {
        return false;
    }
    !PAINTED.swap(true, Ordering::SeqCst)
}

pub(super) fn sync_input_window(recording: Option<&RecordingScene>) {
    let value = super::child::INPUT_HWND.load(Ordering::SeqCst);
    if value == 0 {
        return;
    }
    let hwnd = HWND(value as *mut std::ffi::c_void);
    unsafe {
        if let Some(recording) = recording.filter(|recording| recording.visible && painted()) {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                recording.rect.x,
                recording.rect.y,
                recording.rect.width.max(1),
                recording.rect.height.max(1),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        } else {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reveal_waits_for_its_own_presentation() {
        assert_eq!(request(false), None);
        assert!(!painted());

        let first = request(true).expect("content asks for a presentation");
        assert_eq!(request(true), None, "one request is enough");
        assert!(!painted());
        assert!(acknowledge(first));
        assert!(painted());
        assert_eq!(request(true), None, "visible content stays revealed");

        // The renderer sleeps with an old frame, so the next reveal waits again.
        assert_eq!(request(false), None);
        assert!(!painted());
        let second = request(true).expect("a new reveal asks again");
        assert!(!acknowledge(first), "a stale presentation reveals nothing");
        assert!(!painted());

        // A lost script is asked for again under a new request.
        retry();
        let third = request(true).expect("a retried reveal asks again");
        assert!(!acknowledge(second));
        assert!(acknowledge(third));
        assert!(painted());
        assert_eq!(request(false), None);
    }
}
