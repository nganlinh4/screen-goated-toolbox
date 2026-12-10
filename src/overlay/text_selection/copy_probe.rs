//! Reads the current selection with a synthetic Ctrl+C without touching the
//! user's clipboard.
//!
//! The probe never empties the clipboard. It records the clipboard sequence
//! number, sends Ctrl+C and accepts clipboard text only after that number
//! moves. When nothing is copied, every clipboard format the user had stays
//! exactly as it was, and text that was already on the clipboard is never
//! mistaken for a selection.

use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_C, VK_CONTROL,
};

/// Delays for one probe: between synthetic key events, between clipboard
/// reads, and how many reads to make before concluding nothing was copied.
pub(super) struct CopyTiming {
    pub key_gap: Duration,
    pub poll_interval: Duration,
    pub polls: usize,
}

pub(super) enum CopyOutcome {
    /// Ctrl+C put this non-blank text on the clipboard.
    Copied(String),
    /// No new text arrived; the clipboard was left untouched.
    NothingCopied,
    /// `should_abort` asked the probe to stop.
    Aborted,
}

#[derive(Debug, PartialEq, Eq)]
enum PollVerdict {
    Wait,
    Accept,
    Reject,
}

/// Judge one clipboard read taken after Ctrl+C. Text counts as the selection
/// only when the clipboard changed since `baseline`; an unreadable or empty
/// clipboard may still be mid-write, so the probe keeps waiting.
fn judge_poll(baseline: u32, current: u32, text: Option<&str>) -> PollVerdict {
    if current == baseline {
        return PollVerdict::Wait;
    }
    match text {
        None | Some("") => PollVerdict::Wait,
        Some(text) if text.trim().is_empty() => PollVerdict::Reject,
        Some(_) => PollVerdict::Accept,
    }
}

/// Send Ctrl+C to the foreground window and return the text it copied.
pub(super) fn copy_selection(timing: CopyTiming, should_abort: impl Fn() -> bool) -> CopyOutcome {
    let baseline = unsafe { GetClipboardSequenceNumber() };
    send_ctrl_c(timing.key_gap);
    for _ in 0..timing.polls {
        if should_abort() {
            return CopyOutcome::Aborted;
        }
        std::thread::sleep(timing.poll_interval);
        let current = unsafe { GetClipboardSequenceNumber() };
        let text = (current != baseline).then(read_clipboard_text).flatten();
        match judge_poll(baseline, current, text.as_deref()) {
            PollVerdict::Wait => {}
            PollVerdict::Reject => return CopyOutcome::NothingCopied,
            PollVerdict::Accept => return CopyOutcome::Copied(text.unwrap_or_default()),
        }
    }
    CopyOutcome::NothingCopied
}

fn read_clipboard_text() -> Option<String> {
    crate::win_raii::ClipboardGuard::open(Some(HWND::default()))
        .and_then(|clipboard| clipboard.read_unicode_text())
}

fn send_ctrl_c(key_gap: Duration) {
    let send = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    };
    send(VK_CONTROL, KEYBD_EVENT_FLAGS(0));
    std::thread::sleep(key_gap);
    send(VK_C, KEYBD_EVENT_FLAGS(0));
    std::thread::sleep(key_gap);
    send(VK_C, KEYEVENTF_KEYUP);
    std::thread::sleep(key_gap);
    send(VK_CONTROL, KEYEVENTF_KEYUP);
}

#[cfg(test)]
#[path = "copy_probe_parity_tests.rs"]
mod parity_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_clipboard_is_never_taken_as_the_selection() {
        assert_eq!(judge_poll(7, 7, Some("old text")), PollVerdict::Wait);
        assert_eq!(judge_poll(0, 0, Some("old text")), PollVerdict::Wait);
    }

    #[test]
    fn new_text_after_the_copy_is_accepted() {
        assert_eq!(judge_poll(7, 8, Some("selected")), PollVerdict::Accept);
        assert_eq!(
            judge_poll(u32::MAX, 0, Some("selected")),
            PollVerdict::Accept
        );
    }

    #[test]
    fn changed_clipboard_without_text_keeps_waiting() {
        assert_eq!(judge_poll(7, 8, None), PollVerdict::Wait);
        assert_eq!(judge_poll(7, 8, Some("")), PollVerdict::Wait);
    }

    #[test]
    fn whitespace_copy_is_not_a_selection() {
        assert_eq!(judge_poll(7, 9, Some(" \r\n\t")), PollVerdict::Reject);
    }
}
