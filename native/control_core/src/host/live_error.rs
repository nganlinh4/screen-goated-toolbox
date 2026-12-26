//! Typed Gemini Live transport/setup/server errors and transient classification.
//!
//! Mirrors the desktop classifier rules (`src/api/gemini_live/setup_failure.rs`):
//! Gemini rejects a key in a setup close reason rather than an HTTP status, and a
//! failure the classifier cannot place is final only when Gemini itself refused
//! the session (a server error frame or a protocol-violation close). An
//! unexplained lost connection stays worth a reconnect.

use std::fmt;

use crate::retry::{FailureKind, ProviderError, failure_kind};

/// Structured error returned by [`HostTransport::open_live_socket`](super::HostTransport::open_live_socket)
/// and [`HostLiveSocket::poll`](super::HostLiveSocket::poll).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveTransportError {
    NoApiKey,
    ServerError {
        code: Option<u16>,
        status: Option<String>,
        message: String,
    },
    SetupFailed {
        transient: bool,
        message: String,
    },
    Transport {
        transient: bool,
        message: String,
    },
    PeerClosed {
        code: Option<u16>,
        reason: String,
    },
}

impl LiveTransportError {
    pub fn from_provider_error(error: ProviderError) -> Self {
        if let Some(code) = error.close_code {
            Self::PeerClosed {
                code: Some(code),
                reason: error.message,
            }
        } else {
            Self::ServerError {
                code: error.http_status,
                status: error.status,
                message: error.message,
            }
        }
    }

    pub fn is_transient(&self) -> bool {
        match self {
            Self::NoApiKey => false,
            Self::SetupFailed { transient, .. } | Self::Transport { transient, .. } => *transient,
            Self::ServerError {
                code,
                status,
                message,
            } => live_report_is_transient(&ProviderError {
                provider: Some("google".to_string()),
                http_status: *code,
                status: status.clone(),
                message: message.clone(),
                ..ProviderError::default()
            }),
            Self::PeerClosed { code: None, .. } => true,
            Self::PeerClosed {
                code: Some(code),
                reason,
            } => live_report_is_transient(&ProviderError {
                provider: Some("google".to_string()),
                close_code: Some(*code),
                message: close_message(reason),
                ..ProviderError::default()
            }),
        }
    }
}

impl fmt::Display for LiveTransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoApiKey => f.write_str("NO_API_KEY:google"),
            Self::ServerError {
                code,
                status,
                message,
            } => write!(
                f,
                "{}",
                ProviderError {
                    provider: Some("google".to_string()),
                    http_status: *code,
                    status: status.clone(),
                    message: message.clone(),
                    ..ProviderError::default()
                }
            ),
            Self::SetupFailed { message, .. } => {
                if message.starts_with("Gemini Live setup error:") {
                    f.write_str(message)
                } else {
                    write!(f, "Gemini Live setup error: {message}")
                }
            }
            Self::Transport { message, .. } => f.write_str(message),
            Self::PeerClosed {
                code: Some(code),
                reason,
            } => write!(
                f,
                "{}",
                ProviderError {
                    provider: Some("google".to_string()),
                    close_code: Some(*code),
                    message: close_message(reason),
                    ..ProviderError::default()
                }
            ),
            Self::PeerClosed { code: None, .. } => {
                f.write_str("Gemini Live connection closed without a close frame")
            }
        }
    }
}

impl std::error::Error for LiveTransportError {}

fn close_message(reason: &str) -> String {
    if reason.trim().is_empty() {
        "the connection closed without a reason".to_string()
    } else {
        reason.to_string()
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
    if let Some(typed) = error.downcast_ref::<LiveTransportError>().or_else(|| {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<LiveTransportError>())
    }) {
        return typed.is_transient();
    }
    let kind = failure_kind(error);
    if kind != FailureKind::Other {
        return kind.is_transient();
    }
    if let Some(report) = error.downcast_ref::<ProviderError>().or_else(|| {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ProviderError>())
    }) {
        return !gemini_refused(report);
    }
    // Without a typed refusal from Gemini or the host's HTTP upgrade layer, an
    // unexplained lost connection stays worth a reconnect.
    true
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

    #[test]
    fn key_quota_and_refusal_failures_are_not_transient() {
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::NoApiKey
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::ServerError {
                code: Some(401),
                status: Some("UNAUTHENTICATED".into()),
                message: "API key not valid. Please pass a valid API key.".into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::ServerError {
                code: Some(429),
                status: Some("RESOURCE_EXHAUSTED".into()),
                message: "quota exceeded".into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::ServerError {
                code: Some(400),
                status: Some("INVALID_ARGUMENT".into()),
                message: "rejected".into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::ServerError {
                code: Some(403),
                status: Some("PERMISSION_DENIED".into()),
                message: "forbidden".into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::ServerError {
                code: Some(404),
                status: Some("NOT_FOUND".into()),
                message: "model not found".into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::PeerClosed {
                code: Some(1011),
                reason:
                    "You exceeded your current quota, please check your plan and billing details."
                        .into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::PeerClosed {
                code: Some(1008),
                reason: "API key expired. Please renew the API key.".into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::PeerClosed {
                code: Some(1008),
                reason: "policy violation".into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::SetupFailed {
                transient: false,
                message: "rejected".into(),
            }
        )));
        assert!(!live_failure_is_transient(&anyhow::anyhow!(
            "API key not valid on connection"
        )));
    }

    #[test]
    fn transport_loss_and_provider_outages_remain_transient() {
        assert!(live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::ServerError {
                code: Some(503),
                status: Some("UNAVAILABLE".into()),
                message: "retry".into(),
            }
        )));
        assert!(live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::PeerClosed {
                code: Some(1011),
                reason: "Internal error encountered.".into(),
            }
        )));
        assert!(live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::PeerClosed {
                code: Some(1000),
                reason: String::new(),
            }
        )));
        assert!(live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::PeerClosed {
                code: None,
                reason: String::new(),
            }
        )));
        assert!(live_failure_is_transient(&anyhow::Error::new(
            LiveTransportError::Transport {
                transient: true,
                message: "read Gemini Live setup response: connection reset".into(),
            }
        )));
        assert!(live_failure_is_transient(&anyhow::anyhow!(
            "failed to lookup address information (os error 11001)"
        )));
    }
}
