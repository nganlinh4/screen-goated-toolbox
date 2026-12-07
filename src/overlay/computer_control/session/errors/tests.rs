use super::*;
use tungstenite::protocol::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;

fn close(code: CloseCode, reason: &'static str) -> anyhow::Error {
    super::super::close_error(Some(&CloseFrame {
        code,
        reason: reason.into(),
    }))
}

#[test]
fn cancellation_retains_its_kind_through_startup_and_retry_context() {
    let error = anyhow::Error::new(SessionStopped)
        .context("stopped while activating the installed integration catalog")
        .context("initial setup failed");
    assert_eq!(failure_kind(&error), SessionFailureKind::Stopped);
    assert_eq!(
        failure_kind(&anyhow::Error::new(SessionStopped).context("quota exceeded")),
        SessionFailureKind::Stopped
    );
}

#[test]
fn rendered_words_cannot_claim_cancellation() {
    for message in [
        "stopped",
        "stopped while activating the installed integration catalog",
    ] {
        assert_ne!(
            failure_kind(&anyhow::anyhow!(message)),
            SessionFailureKind::Stopped,
            "{message}"
        );
    }
}

#[test]
fn connection_deadline_is_a_failure_and_cancellation_still_wins() {
    let stop = AtomicBool::new(false);
    let attempt_stop = AtomicBool::new(false);
    assert!(check_connection_attempt(&stop, Some(&attempt_stop), None).is_ok());
    let deadline = Instant::now();
    let error = check_connection_attempt(&stop, Some(&attempt_stop), Some(deadline)).unwrap_err();
    assert_eq!(failure_kind(&error), SessionFailureKind::Transient);
    attempt_stop.store(true, Ordering::SeqCst);
    let error = check_connection_attempt(&stop, Some(&attempt_stop), Some(deadline)).unwrap_err();
    assert_eq!(failure_kind(&error), SessionFailureKind::Stopped);
    attempt_stop.store(false, Ordering::SeqCst);
    stop.store(true, Ordering::SeqCst);
    let error = check_connection_attempt(&stop, None, None).unwrap_err();
    assert_eq!(failure_kind(&error), SessionFailureKind::Stopped);
}

#[test]
fn quota_close_during_setup_is_final_and_keeps_its_cause_through_context() {
    let error = close(
        CloseCode::Error,
        "You exceeded your current quota, please check your plan and billing details. For more information on this error, head to: https://ai.google.dev/gemini-api/docs/rate-limits.",
    )
    .context("initial setup failed");
    assert_eq!(failure_kind(&error), SessionFailureKind::Final);
    let failure = crate::user_failure::UserFailure::from_error(&error);
    assert_eq!(
        failure.kind,
        crate::user_failure::FailureKind::QuotaExhausted
    );
    assert_eq!(failure.provider.as_deref(), Some("google"));
}

#[test]
fn key_closes_are_credential_failures() {
    for reason in [
        "API key expired. Please renew the API key.",
        "API key not valid. Please pass a valid API key.",
    ] {
        assert_eq!(
            failure_kind(&close(CloseCode::Policy, reason)),
            SessionFailureKind::Credential,
            "{reason}"
        );
    }
    assert_eq!(
        failure_kind(&anyhow::anyhow!("NO_API_KEY:gemini")),
        SessionFailureKind::Credential
    );
    for unrelated in [
        "timed out waiting for setupComplete",
        "HTTP error: 400 Bad Request",
        "quota exceeded",
        "connection reset",
    ] {
        assert_ne!(
            failure_kind(&anyhow::anyhow!(unrelated)),
            SessionFailureKind::Credential,
            "{unrelated}"
        );
    }
}

#[test]
fn unsupported_model_and_protocol_closes_are_final_but_outages_retry() {
    assert_eq!(
        failure_kind(&close(
            CloseCode::Policy,
            "models/gemini-x is not found for API version v1beta, or is not supported for bidiGenerateContent."
        )),
        SessionFailureKind::Final
    );
    assert_eq!(
        failure_kind(&close(
            CloseCode::Invalid,
            "Request contains an invalid argument."
        )),
        SessionFailureKind::Final
    );
    assert_eq!(
        failure_kind(&close(CloseCode::Error, "Internal error encountered.")),
        SessionFailureKind::Transient
    );
    assert_eq!(
        failure_kind(&super::super::close_error(None)),
        SessionFailureKind::Transient
    );
}

#[test]
fn structured_provider_limits_survive_context_and_message_truncation() {
    for (status, expected) in [
        (
            serde_json::json!({"code":429,"message":"try later"}),
            SessionFailureKind::Transient,
        ),
        (
            serde_json::json!({"status":"RESOURCE_EXHAUSTED","message":"limit"}),
            SessionFailureKind::Final,
        ),
        (
            serde_json::json!({"status":"RESOURCE_EXHAUSTED","message":"x".repeat(3000)}),
            SessionFailureKind::Final,
        ),
    ] {
        let raw = serde_json::json!({"error":status,"setupComplete":{}}).to_string();
        let error = super::super::setup_frame_ready(&raw)
            .unwrap_err()
            .context("initial setup failed");
        assert_eq!(failure_kind(&error), expected, "{raw}");
    }
}

#[test]
fn a_refused_setup_frame_without_a_known_cause_is_final() {
    let raw = serde_json::json!({"error":{"code":400,"status":"INVALID_ARGUMENT","message":"unsupported setup"}})
        .to_string();
    let error = super::super::setup_frame_ready(&raw).unwrap_err();
    assert_eq!(failure_kind(&error), SessionFailureKind::Final);
}

#[test]
fn upgrade_refusals_follow_their_http_status() {
    for (status, expected) in [
        (429, SessionFailureKind::Transient),
        (400, SessionFailureKind::Final),
        (403, SessionFailureKind::Final),
        (404, SessionFailureKind::Final),
        (503, SessionFailureKind::Transient),
    ] {
        let response = tungstenite::http::Response::builder()
            .status(status)
            .body(Some(b"refused".to_vec()))
            .unwrap();
        let error =
            anyhow::Error::new(tungstenite::Error::Http(Box::new(response))).context("connect");
        assert_eq!(failure_kind(&error), expected, "{status}");
    }
}

#[test]
fn offline_is_transient() {
    let error = anyhow::anyhow!(
        "failed to lookup address information: No such host is known. (os error 11001)"
    );
    assert_eq!(failure_kind(&error), SessionFailureKind::Transient);
    assert_eq!(
        crate::user_failure::UserFailure::from_error(&error).kind,
        crate::user_failure::FailureKind::Offline
    );
}
