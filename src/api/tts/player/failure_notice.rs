//! One badge per failed speech request, without repeating the same cause for
//! every queued request of an auto-speak or read-aloud run.

use std::time::{Duration, Instant};

use crate::user_failure::{FailureKind, UserFailure};

/// A cause that keeps repeating within this gap of its last occurrence is
/// already on screen; a new attempt after a quiet spell is shown again.
const REPEAT_GAP: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct FailureNotices {
    last: Option<(FailureKind, Option<String>, Instant)>,
}

impl FailureNotices {
    pub(super) fn report(&mut self, error: &anyhow::Error) {
        let failure = crate::api::tts::failure::classify(error);
        crate::log_info!("[TTS Playback] failed: {error:#}");
        if self.admit(&failure, Instant::now()) {
            let lang = crate::user_failure::ui_language();
            crate::user_failure::notify(&failure, Some(crate::api::tts::failure::feature(&lang)));
        }
    }

    /// Speech played again, so the next failure is news.
    pub(super) fn played(&mut self) {
        self.last = None;
    }

    fn admit(&mut self, failure: &UserFailure, now: Instant) -> bool {
        let repeated = self.last.as_ref().is_some_and(|(kind, provider, at)| {
            *kind == failure.kind
                && *provider == failure.provider
                && now.duration_since(*at) < REPEAT_GAP
        });
        self.last = Some((failure.kind, failure.provider.clone(), now));
        !repeated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(kind: FailureKind, provider: &str) -> UserFailure {
        UserFailure {
            kind,
            provider: Some(provider.to_string()),
            model: None,
            retry_after: None,
            detail: String::new(),
            connection_lost: false,
        }
    }

    #[test]
    fn a_queue_failing_for_one_cause_shows_one_badge() {
        let mut notices = FailureNotices::default();
        let start = Instant::now();
        let quota = failure(FailureKind::QuotaExhausted, "google");
        let shown: Vec<bool> = (0..6)
            .map(|step| notices.admit(&quota, start + Duration::from_secs(step * 4)))
            .collect();
        assert_eq!(shown, [true, false, false, false, false, false]);
    }

    #[test]
    fn a_new_cause_a_quiet_spell_or_successful_speech_shows_it_again() {
        let mut notices = FailureNotices::default();
        let start = Instant::now();
        let offline = failure(FailureKind::Offline, "edge-tts");
        assert!(notices.admit(&offline, start));
        assert!(notices.admit(&failure(FailureKind::Timeout, "edge-tts"), start));
        assert!(notices.admit(&offline, start));
        assert!(notices.admit(&offline, start + REPEAT_GAP));
        notices.played();
        assert!(notices.admit(&offline, start + REPEAT_GAP));
    }
}
