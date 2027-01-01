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

impl CopyTiming {
    fn polls_per_gap(&self) -> usize {
        self.key_gap
            .as_micros()
            .div_ceil(self.poll_interval.as_micros().max(1)) as usize
    }
}

#[derive(Debug, PartialEq, Eq)]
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
    let probe = Probe {
        timing,
        should_abort,
        send_key,
        sequence: || unsafe { GetClipboardSequenceNumber() },
        read_text: read_clipboard_text,
    };
    probe.run()
}

struct Probe<Abort, Key, Sequence, Read> {
    timing: CopyTiming,
    should_abort: Abort,
    send_key: Key,
    sequence: Sequence,
    read_text: Read,
}

impl<Abort, Key, Sequence, Read> Probe<Abort, Key, Sequence, Read>
where
    Abort: Fn() -> bool,
    Key: Fn(VIRTUAL_KEY, KEYBD_EVENT_FLAGS),
    Sequence: Fn() -> u32,
    Read: Fn() -> Option<String>,
{
    /// Programs copy when C goes down, so the clipboard is watched while the
    /// keys are still held. Every outcome releases them.
    fn run(&self) -> CopyOutcome {
        let baseline = (self.sequence)();
        let polls_per_gap = self.timing.polls_per_gap();
        (self.send_key)(VK_CONTROL, KEYBD_EVENT_FLAGS(0));
        std::thread::sleep(self.timing.key_gap);
        (self.send_key)(VK_C, KEYBD_EVENT_FLAGS(0));
        let mut seen = baseline;
        let mut outcome = self.watch(baseline, &mut seen, polls_per_gap);
        (self.send_key)(VK_C, KEYEVENTF_KEYUP);
        if outcome.is_none() {
            outcome = self.watch(baseline, &mut seen, polls_per_gap);
        }
        (self.send_key)(VK_CONTROL, KEYEVENTF_KEYUP);
        outcome
            .or_else(|| self.watch(baseline, &mut seen, self.timing.polls))
            .unwrap_or(CopyOutcome::NothingCopied)
    }

    /// Reads only once the clipboard held still for one poll, so a program
    /// that writes it in several steps is not locked out halfway.
    fn watch(&self, baseline: u32, seen: &mut u32, polls: usize) -> Option<CopyOutcome> {
        for _ in 0..polls {
            if (self.should_abort)() {
                return Some(CopyOutcome::Aborted);
            }
            std::thread::sleep(self.timing.poll_interval);
            let current = (self.sequence)();
            let settled = std::mem::replace(seen, current) == current;
            let text = (settled && current != baseline)
                .then(&self.read_text)
                .flatten();
            match judge_poll(baseline, current, text.as_deref()) {
                PollVerdict::Wait => {}
                PollVerdict::Reject => return Some(CopyOutcome::NothingCopied),
                PollVerdict::Accept => {
                    return Some(CopyOutcome::Copied(text.unwrap_or_default()));
                }
            }
        }
        None
    }
}

fn read_clipboard_text() -> Option<String> {
    crate::win_raii::ClipboardGuard::open(Some(HWND::default()))
        .and_then(|clipboard| clipboard.read_unicode_text())
}

fn send_key(vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) {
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
}

#[cfg(test)]
#[path = "copy_probe_parity_tests.rs"]
mod parity_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Runs a probe against a program that changes the clipboard on the given
    /// sequence reads, and returns the outcome, the keys sent and the reads made.
    fn simulate(
        changes_at: &[usize],
        text: Option<&str>,
        abort_at: usize,
    ) -> (CopyOutcome, Vec<(u16, bool)>, usize) {
        let keys = RefCell::new(Vec::new());
        let reads = Cell::new(0);
        let outcome = Probe {
            timing: CopyTiming {
                key_gap: Duration::from_millis(3),
                poll_interval: Duration::from_millis(1),
                polls: 6,
            },
            should_abort: || reads.get() >= abort_at,
            send_key: |vk: VIRTUAL_KEY, flags| {
                keys.borrow_mut().push((vk.0, flags == KEYEVENTF_KEYUP));
            },
            sequence: || {
                let read = reads.replace(reads.get() + 1);
                changes_at.iter().filter(|at| read >= **at).count() as u32
            },
            read_text: || text.map(str::to_string),
        }
        .run();
        (outcome, keys.into_inner(), reads.get())
    }

    fn whole_shortcut() -> Vec<(u16, bool)> {
        vec![
            (VK_CONTROL.0, false),
            (VK_C.0, false),
            (VK_C.0, true),
            (VK_CONTROL.0, true),
        ]
    }

    #[test]
    fn a_quick_copy_is_read_before_the_key_pauses_end() {
        let (outcome, keys, reads) = simulate(&[1], Some("selected"), usize::MAX);
        assert_eq!(outcome, CopyOutcome::Copied("selected".to_string()));
        assert_eq!(keys, whole_shortcut());
        assert_eq!(reads, 3, "baseline, change, settled");
    }

    #[test]
    fn a_copy_written_in_steps_is_read_after_the_last_one() {
        let (outcome, keys, reads) = simulate(&[1, 2, 3, 4], Some("selected"), usize::MAX);
        assert_eq!(outcome, CopyOutcome::Copied("selected".to_string()));
        assert_eq!(keys, whole_shortcut());
        assert_eq!(reads, 6);
    }

    #[test]
    fn every_outcome_releases_the_keys() {
        for (changes, text, abort_at, expected) in [
            (vec![], Some("old"), usize::MAX, CopyOutcome::NothingCopied),
            (vec![1], Some("  "), usize::MAX, CopyOutcome::NothingCopied),
            (vec![1], None, usize::MAX, CopyOutcome::NothingCopied),
            (
                vec![9],
                Some("late"),
                usize::MAX,
                CopyOutcome::Copied("late".to_string()),
            ),
            (vec![], None, 0, CopyOutcome::Aborted),
            (vec![], None, 5, CopyOutcome::Aborted),
        ] {
            let (outcome, keys, _) = simulate(&changes, text, abort_at);
            assert_eq!(outcome, expected);
            assert_eq!(keys, whole_shortcut());
        }
    }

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
