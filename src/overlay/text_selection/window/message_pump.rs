//! Message pumping for the badge thread while it polls.
//!
//! The badge thread owns a `WH_KEYBOARD_LL` hook, whose callbacks run only
//! when this thread retrieves messages. Every wait between polls therefore
//! wakes for queued or sent messages instead of sleeping, so keystrokes
//! system-wide are never held for a poll interval.

use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT,
};

/// Dispatch every queued message. Returns `false` once `WM_QUIT` is retrieved.
pub(super) fn drain_messages() -> bool {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

/// Keep dispatching messages as they arrive until `deadline`. Returns `false`
/// once `WM_QUIT` is retrieved.
pub(super) fn pump_until(deadline: Instant) -> bool {
    loop {
        if !drain_messages() {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        unsafe {
            MsgWaitForMultipleObjectsEx(
                None,
                wait_timeout_ms(remaining),
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }
}

/// Whole milliseconds to wait for `remaining`, rounded up so a sub-millisecond
/// remainder does not spin.
fn wait_timeout_ms(remaining: Duration) -> u32 {
    let millis = remaining.as_nanos().div_ceil(1_000_000);
    u32::try_from(millis).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};

    #[test]
    fn wait_timeout_rounds_partial_milliseconds_up() {
        assert_eq!(wait_timeout_ms(Duration::from_micros(1)), 1);
        assert_eq!(wait_timeout_ms(Duration::from_millis(16)), 16);
        assert_eq!(wait_timeout_ms(Duration::from_micros(15_001)), 16);
    }

    #[test]
    fn pump_returns_at_deadline_and_stops_on_quit() {
        let started = Instant::now();
        assert!(pump_until(started + Duration::from_millis(20)));
        assert!(started.elapsed() >= Duration::from_millis(20));

        let thread = unsafe { GetCurrentThreadId() };
        unsafe {
            PostThreadMessageW(thread, WM_APP, WPARAM(0), LPARAM(0)).unwrap();
            PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)).unwrap();
        }
        assert!(!pump_until(Instant::now() + Duration::from_secs(5)));
    }

    #[test]
    fn pump_wakes_for_a_message_posted_during_the_wait() {
        let thread = unsafe { GetCurrentThreadId() };
        // Force this thread's message queue to exist before another thread posts.
        assert!(drain_messages());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        });
        let started = Instant::now();
        assert!(!pump_until(started + Duration::from_secs(5)));
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
