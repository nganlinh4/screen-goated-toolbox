//! Whether a Gemini Live failure is worth a reconnect, shared by every Live
//! client (TTS, preset dictation, realtime transcription, S2S, Translation
//! Gummy).
//!
//! The shared classifier ([`crate::user_failure`]) decides what a failure
//! means. Live adds two facts: Gemini rejects a key in a setup close reason
//! rather than an HTTP status, and a failure the classifier cannot place is
//! final only when Gemini itself refused the session (a server error frame, an
//! upgrade refusal, or a protocol-violation close). An unexplained lost
//! connection stays worth a reconnect.

use super::ready_session::LiveSetupServerError;
use crate::user_failure::{FailureKind, ProviderError, failure_kind, typed_cause};

/// Reconnect budget shared by Live transcription streams (host only).
#[cfg(not(feature = "recorder-worker"))]
pub const LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS: u32 = 6;

pub const NO_API_KEY: &str = "NO_API_KEY:gemini";
pub const INVALID_API_KEY: &str = "INVALID_API_KEY:gemini";

/// The shared key error code when the failure is a missing or rejected
/// Gemini key, from a coded error or a Live setup rejection.
pub fn live_api_key_error_code(error: &anyhow::Error) -> Option<&'static str> {
    match failure_kind(error) {
        FailureKind::MissingKey => Some(NO_API_KEY),
        FailureKind::InvalidKey => Some(INVALID_API_KEY),
        _ => None,
    }
}

/// Whether reconnecting can clear what Gemini reported.
pub fn live_report_is_transient(report: &ProviderError) -> bool {
    match report.kind() {
        FailureKind::Other => !gemini_refused(report),
        kind => kind.is_transient(),
    }
}

/// Whether reconnecting can clear a Live failure of any origin.
pub fn live_failure_is_transient(error: &anyhow::Error) -> bool {
    if let Some(setup) = typed_cause::<LiveSetupServerError>(error) {
        return setup.server.retryable;
    }
    let kind = failure_kind(error);
    if kind != FailureKind::Other {
        return kind.is_transient();
    }
    if let Some(report) = typed_cause::<ProviderError>(error) {
        return !gemini_refused(report);
    }
    // An upgrade refusal the classifier could not place (408, 429 and 5xx
    // already have kinds) is a client error a retry repeats.
    !matches!(
        typed_cause::<tungstenite::Error>(error),
        Some(tungstenite::Error::Http(_))
    )
}

/// A server error frame or a close for a protocol violation, invalid data or
/// an oversized message: the same session would be refused again.
fn gemini_refused(report: &ProviderError) -> bool {
    report
        .close_code
        .is_none_or(|code| matches!(code, 1002 | 1003 | 1007 | 1008 | 1009))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::gemini_live::ready_session::LiveCloseInfo;

    #[test]
    fn setup_close_reason_with_rejected_key_maps_to_invalid_key() {
        let error = anyhow::anyhow!(
            "Gemini Live peer closed during setup (code 1007: API key not valid. Please pass a valid API key.)"
        )
        .context("TTS setup");
        assert_eq!(live_api_key_error_code(&error), Some(INVALID_API_KEY));
        let expired = anyhow::anyhow!("Gemini Live setup error: API_KEY_EXPIRED");
        assert_eq!(live_api_key_error_code(&expired), Some(INVALID_API_KEY));
        let typed = anyhow::Error::new(
            LiveCloseInfo {
                code: 1007,
                reason: "API key not valid. Please pass a valid API key.".into(),
            }
            .report(),
        );
        assert_eq!(live_api_key_error_code(&typed), Some(INVALID_API_KEY));
    }

    #[test]
    fn quota_and_network_failures_are_not_key_errors() {
        for message in [
            "Gemini Live setup error: RESOURCE_EXHAUSTED quota exceeded",
            "Gemini Live setup timed out",
            "read Gemini Live setup response: connection reset",
        ] {
            assert_eq!(live_api_key_error_code(&anyhow::anyhow!(message)), None);
        }
    }

    #[test]
    fn key_and_quota_closes_are_final_but_transport_loss_is_not() {
        let close = |code, reason: &str| {
            anyhow::Error::new(
                LiveCloseInfo {
                    code,
                    reason: reason.into(),
                }
                .report(),
            )
        };
        assert!(!live_failure_is_transient(&close(
            1011,
            "You exceeded your current quota, please check your plan and billing details."
        )));
        assert!(!live_failure_is_transient(&close(
            1008,
            "API key expired. Please renew the API key."
        )));
        assert!(!live_failure_is_transient(&close(1008, "policy violation")));
        assert!(live_failure_is_transient(&close(
            1011,
            "Internal error encountered."
        )));
        assert!(live_failure_is_transient(&close(1000, "")));
        assert!(live_failure_is_transient(&anyhow::anyhow!(
            "read Gemini Live setup response: connection reset"
        )));
        let offline = anyhow::anyhow!("failed to lookup address information (os error 11001)");
        assert!(live_failure_is_transient(&offline));
    }

    #[test]
    fn server_reports_retry_only_when_the_classifier_says_it_can_clear() {
        let report = |code, status: &str| ProviderError {
            provider: Some("google"),
            http_status: Some(code),
            status: Some(status.into()),
            message: "rejected".into(),
            ..ProviderError::default()
        };
        assert!(live_report_is_transient(&report(503, "UNAVAILABLE")));
        assert!(!live_report_is_transient(&report(
            429,
            "RESOURCE_EXHAUSTED"
        )));
        assert!(!live_report_is_transient(&report(400, "INVALID_ARGUMENT")));
    }
}
