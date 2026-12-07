//! What broke a live connection mid-session, and whether replacing the
//! transport can help. Provider closes and top-level error frames become typed
//! reports, so their reason decides between a reconnect and ending the session
//! with that reason, and the session end records the classified kind.

use super::*;

/// Decide what a lost or refused connection means. A transient cause is kept
/// for the reconnect-limit report and `None` is returned so the caller
/// reconnects; any other cause comes back to end the session with it.
pub(super) fn assess(
    state: &mut Reader,
    trigger: &'static str,
    error: anyhow::Error,
) -> Option<anyhow::Error> {
    let reconnect = session::failure_kind(&error) == session::SessionFailureKind::Transient;
    overlay::push_log(format!(
        "connection lost ({trigger}): {error:#}{}",
        if reconnect { " - reconnecting" } else { "" }
    ));
    telemetry::event(
        "connection_lost",
        "runtime",
        Privacy::Safe,
        serde_json::json!({
            "trigger": trigger,
            "failure_kind": telemetry::failure_kind_code(&error),
            "reconnect": reconnect,
        }),
    );
    if reconnect {
        state.last_connection_loss = Some(error);
        None
    } else {
        Some(error)
    }
}

/// A top-level provider `error` frame, recognized by its JSON location. The
/// engine's decoder only summarizes it, so the host reads it first.
pub(super) fn provider_error_frame(raw: &str) -> Option<anyhow::Error> {
    if !raw.contains("\"error\"") {
        return None;
    }
    let frame = crate::api::gemini_live::server_frame::parse_server_frame(raw).ok()?;
    frame.server_error().map(anyhow::Error::new)
}

/// The model stopped answering a turn it owed; recorded as the loss cause.
pub(super) fn silence(silent: Duration) -> anyhow::Error {
    anyhow::anyhow!("Gemini Live timed out: no reply for {} s", silent.as_secs())
}

/// The `session_end` reason: a user stop, the executor, or the classified kind.
pub(super) fn exit_reason(result: &anyhow::Result<()>, current: &'static str) -> &'static str {
    let Err(error) = result else {
        return current;
    };
    if error.is::<results::ExecutorDisconnected>() {
        "action_executor_disconnected"
    } else if session::failure_kind(error) == session::SessionFailureKind::Stopped {
        "stopped"
    } else {
        telemetry::failure_kind_code(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mid_session_error_frames_are_found_structurally() {
        let quota = serde_json::json!({"error": {
            "code": 429,
            "status": "RESOURCE_EXHAUSTED",
            "message": "You exceeded your current quota, please check your plan and billing details."
        }})
        .to_string();
        let error = provider_error_frame(&quota).unwrap();
        assert_eq!(
            session::failure_kind(&error),
            session::SessionFailureKind::Final
        );
        let transcript = serde_json::json!({"serverContent": {"outputTranscription":
            {"text": "the \"error\" was fixed"}}})
        .to_string();
        assert!(provider_error_frame(&transcript).is_none());
        assert!(provider_error_frame(r#"{"serverContent":{"turnComplete":true}}"#).is_none());
    }

    #[test]
    fn transient_losses_are_kept_for_the_reconnect_limit_and_final_ones_end_the_session() {
        let mut state = Reader::default();
        let outage = session::close_error(Some(&tungstenite::protocol::CloseFrame {
            code: tungstenite::protocol::frame::coding::CloseCode::Error,
            reason: "Internal error encountered.".into(),
        }));
        assert!(assess(&mut state, "socket_close", outage).is_none());
        assert!(state.last_connection_loss.is_some());

        let quota = session::close_error(Some(&tungstenite::protocol::CloseFrame {
            code: tungstenite::protocol::frame::coding::CloseCode::Error,
            reason: "You exceeded your current quota, please check your plan and billing details."
                .into(),
        }));
        let ended = assess(&mut state, "socket_close", quota).unwrap();
        assert_eq!(
            exit_reason(&Err(ended), "external_stop_flag"),
            "quota_exhausted"
        );
        assert_eq!(
            exit_reason(&Err(session::SessionStopped.into()), "external_stop_flag"),
            "stopped"
        );
        assert_eq!(
            exit_reason(&Ok(()), "external_stop_flag"),
            "external_stop_flag"
        );
    }

    #[test]
    fn silence_is_reported_as_a_timeout() {
        assert_eq!(
            crate::user_failure::UserFailure::from_error(&silence(Duration::from_secs(45))).kind,
            crate::user_failure::FailureKind::Timeout
        );
    }
}
