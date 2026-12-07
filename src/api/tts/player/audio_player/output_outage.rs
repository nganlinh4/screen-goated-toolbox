//! One "no audio output" notice per outage. It shows when speech is waiting,
//! or a request starts, while the output device cannot be opened, and not
//! again until the device has opened once.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::user_failure::{FailureKind, UserFailure, failure_kind, local};

#[derive(Default)]
pub(in crate::api::tts::player) struct OutputOutage {
    down: AtomicBool,
    notified: AtomicBool,
}

impl OutputOutage {
    /// The output stream opened; any outage is over.
    pub(super) fn opened(&self) {
        self.down.store(false, Ordering::SeqCst);
        self.notified.store(false, Ordering::SeqCst);
    }

    /// A stream ended in `error`; reports an open failure while audio waits.
    pub(super) fn stream_failed(&self, error: &anyhow::Error, audio_waiting: bool) {
        if failure_kind(error) != FailureKind::AudioOutputUnavailable {
            return;
        }
        self.down.store(true, Ordering::SeqCst);
        if audio_waiting && self.claim() {
            notify(UserFailure::from_error(error));
        }
    }

    /// A speech request starts; it can't be heard while the output is down.
    pub(super) fn request_started(&self) {
        if self.down.load(Ordering::SeqCst) && self.claim() {
            notify(UserFailure::from_error(&local(
                FailureKind::AudioOutputUnavailable,
                "audio output is still unavailable",
            )));
        }
    }

    fn claim(&self) -> bool {
        !self.notified.swap(true, Ordering::SeqCst)
    }
}

fn notify(failure: UserFailure) {
    crate::user_failure::notify(&failure, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_claim_per_outage_and_a_new_one_after_recovery() {
        let outage = OutputOutage::default();
        outage.down.store(true, Ordering::SeqCst);
        assert!(outage.claim());
        assert!(!outage.claim());
        outage.opened();
        assert!(!outage.down.load(Ordering::SeqCst));
        assert!(outage.claim());
    }

    #[test]
    fn only_open_failures_mark_the_output_down() {
        let outage = OutputOutage::default();
        outage.stream_failed(
            &anyhow::anyhow!("Windows default audio output changed; rebuilding TTS output"),
            false,
        );
        assert!(!outage.down.load(Ordering::SeqCst));
        outage.stream_failed(
            &local(FailureKind::AudioOutputUnavailable, "Element not found."),
            false,
        );
        assert!(outage.down.load(Ordering::SeqCst));
        assert!(
            !outage.notified.load(Ordering::SeqCst),
            "nothing is waiting to play"
        );
    }
}
