//! Host-owned validation of the provider's transport setup acknowledgement,
//! and the one setup wait used by initial connects and reconnects.

use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use sgt_computer_control_protocol::MAX_PROVIDER_FRAME_BYTES;
use tungstenite::Message;
use tungstenite::protocol::CloseFrame;

use crate::api::gemini_live::ready_session::{LiveCloseInfo, peer_close_error};
use crate::api::gemini_live::transport::{
    is_transient_socket_read_error, set_socket_short_timeout,
};

use super::Sock;

/// Longest provider message kept in a typed report; full frames never enter logs.
const REPORT_MESSAGE_CHARS: usize = 1024;
const SETUP_WAIT: Duration = Duration::from_secs(15);

pub(in crate::overlay::computer_control) fn setup_frame_ready(message: &str) -> Result<bool> {
    ensure!(
        message.len() <= MAX_PROVIDER_FRAME_BYTES,
        "Live setup frame exceeds its size limit"
    );
    let frame = crate::api::gemini_live::server_frame::parse_server_frame(message)?;
    if let Some(mut report) = frame.server_error() {
        report.message = report.message.chars().take(REPORT_MESSAGE_CHARS).collect();
        return Err(anyhow::Error::new(report));
    }
    if frame.setup_complete {
        let root: serde_json::Value = serde_json::from_str(message)?;
        ensure!(
            root["setupComplete"].is_object(),
            "Live setup acknowledgement is malformed"
        );
    }
    Ok(frame.setup_complete)
}

/// A provider close as a typed report, so its reason (quota, rejected key,
/// unsupported model) decides the wording and whether to retry.
pub(in crate::overlay::computer_control) fn close_error(
    frame: Option<&CloseFrame>,
) -> anyhow::Error {
    let close = frame.map(|frame| LiveCloseInfo {
        code: frame.code.into(),
        reason: frame.reason.chars().take(REPORT_MESSAGE_CHARS).collect(),
    });
    peer_close_error(close.as_ref())
}

/// Wait for `setupComplete`. `check` ends the wait for a stop or an expired
/// attempt; a close, error frame or read failure keeps its typed cause.
pub(in crate::overlay::computer_control) fn wait_for_setup(
    socket: &mut Sock,
    mut check: impl FnMut() -> Result<()>,
) -> Result<()> {
    set_socket_short_timeout(socket)?;
    let deadline = Instant::now() + SETUP_WAIT;
    loop {
        check()?;
        if Instant::now() > deadline {
            anyhow::bail!("timed out waiting for setupComplete");
        }
        let text = match socket.read() {
            Ok(Message::Text(text)) => text.to_string(),
            Ok(Message::Binary(bytes)) => match String::from_utf8(bytes.to_vec()) {
                Ok(text) => text,
                Err(_) => continue,
            },
            Ok(Message::Close(frame)) => return Err(close_error(frame.as_ref())),
            Ok(_) => continue,
            Err(error) if is_transient_socket_read_error(&error) => continue,
            Err(error) => return Err(anyhow::Error::new(error).context("setup read failed")),
        };
        if setup_frame_ready(&text)? {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_failure::{FailureKind, UserFailure};
    use tungstenite::protocol::frame::coding::CloseCode;

    #[test]
    fn setup_uses_structural_acknowledgement_and_rejects_wrong_shapes() {
        assert!(setup_frame_ready(r#"{"setupComplete":{}}"#).unwrap());
        assert!(
            !setup_frame_ready(r#"{"note":"setupComplete","nested":{"setupComplete":{}}}"#)
                .unwrap()
        );
        for value in ["null", "false", "true", "[]", r#""ack""#] {
            assert!(setup_frame_ready(&format!(r#"{{"setupComplete":{value}}}"#)).is_err());
        }
        assert!(setup_frame_ready("not json").is_err());
        assert!(setup_frame_ready(&"x".repeat(MAX_PROVIDER_FRAME_BYTES + 1)).is_err());
    }

    #[test]
    fn provider_error_wins_over_a_conflicting_setup_acknowledgement() {
        for (error, kind) in [
            (
                serde_json::json!({"code": 429, "status": "RESOURCE_EXHAUSTED", "message": "quota exhausted"}),
                FailureKind::QuotaExhausted,
            ),
            (
                serde_json::json!({"code": 400, "status": "INVALID_ARGUMENT", "message": "unsupported setup"}),
                FailureKind::Other,
            ),
            (
                serde_json::json!({"message": "API key expired. Please renew the API key."}),
                FailureKind::InvalidKey,
            ),
        ] {
            let raw = serde_json::json!({"error": error, "setupComplete": {}}).to_string();
            let error = setup_frame_ready(&raw).unwrap_err();
            let failure = UserFailure::from_error(&error);
            assert_eq!(failure.kind, kind, "{raw}");
            assert_eq!(failure.provider.as_deref(), Some("google"));
        }
    }

    #[test]
    fn close_frames_keep_their_reason_as_a_typed_report() {
        let frame = CloseFrame {
            code: CloseCode::Error,
            reason: "You exceeded your current quota, please check your plan and billing details."
                .into(),
        };
        let failure = UserFailure::from_error(&close_error(Some(&frame)));
        assert_eq!(failure.kind, FailureKind::QuotaExhausted);
        assert!(failure.detail.contains("exceeded your current quota"));
        // A close without a frame is a lost connection, which a reconnect can clear.
        let silent = UserFailure::from_error(&close_error(None));
        assert_eq!(silent.kind, FailureKind::Offline);
        assert!(silent.connection_lost);
    }
}
