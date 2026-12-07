//! What a legacy S2S run tells the user about failed segments: a failure
//! retrying cannot fix (quota, rejected key) ends the run once with its real
//! cause; a transient one is shown once per kind, never once per segment.

use std::collections::HashSet;
use std::sync::Mutex;

use crate::api::gemini_live::setup_failure::live_failure_is_transient;
use crate::user_failure::{FailureKind, UserFailure};

#[derive(Default)]
pub(super) struct S2sFailureGate {
    fatal: Mutex<Option<anyhow::Error>>,
    shown: Mutex<HashSet<FailureKind>>,
}

impl S2sFailureGate {
    /// Records a failed segment; returns the transient failure to show, if
    /// its kind has not been shown in this run yet.
    pub(super) fn record(&self, error: anyhow::Error) -> Option<UserFailure> {
        if !live_failure_is_transient(&error) {
            let mut fatal = self.fatal.lock().unwrap_or_else(|e| e.into_inner());
            fatal.get_or_insert(error);
            return None;
        }
        let failure = UserFailure::from_error(&error);
        self.shown
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(failure.kind)
            .then_some(failure)
    }

    /// The failure that ends the run, once.
    pub(super) fn take_fatal(&self) -> Option<anyhow::Error> {
        self.fatal.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::gemini_live::ready_session::LiveCloseInfo;

    fn close(code: u16, reason: &str) -> anyhow::Error {
        anyhow::Error::new(
            LiveCloseInfo {
                code,
                reason: reason.into(),
            }
            .report(),
        )
    }

    #[test]
    fn fatal_failures_end_the_run_and_transient_ones_show_once_per_kind() {
        let gate = S2sFailureGate::default();
        let outage = || close(1011, "The service is currently unavailable.");
        assert_eq!(
            gate.record(outage()).map(|failure| failure.kind),
            Some(FailureKind::ProviderOutage)
        );
        assert!(gate.record(outage()).is_none(), "no badge per segment");
        assert!(gate.take_fatal().is_none());

        assert!(
            gate.record(close(1011, "You exceeded your current quota."))
                .is_none()
        );
        assert!(gate.record(close(1007, "API key not valid.")).is_none());
        let fatal = gate.take_fatal().expect("quota ends the run");
        assert_eq!(
            crate::user_failure::failure_kind(&fatal),
            FailureKind::QuotaExhausted,
            "the first fatal cause is kept"
        );
        assert!(gate.take_fatal().is_none());
    }
}
