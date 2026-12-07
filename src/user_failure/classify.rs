//! Turning an error into a [`UserFailure`]: the kind comes from the shared
//! classifier in `report`; this adds the provider and the cause to show.

use super::report::kind_of_text;
use super::{
    FailureKind, LocalFailure, ProviderError, UserFailure, cause_dropped_connection,
    dropped_connection_text, failure_kind, one_line, provider_of_text, typed_cause,
};

pub(super) fn from_error(error: &anyhow::Error) -> UserFailure {
    let kind = failure_kind(error);
    if let Some(local) = typed_cause::<LocalFailure>(error) {
        return UserFailure {
            kind,
            provider: None,
            model: None,
            retry_after: None,
            detail: one_line(&local.detail),
            connection_lost: false,
        };
    }
    if let Some(report) = typed_cause::<ProviderError>(error) {
        return UserFailure {
            kind,
            provider: report
                .provider
                .map(str::to_string)
                .or_else(|| provider_of_text(&report.to_string().to_ascii_lowercase())),
            model: None,
            retry_after: None,
            detail: one_line(&report.message),
            connection_lost: kind == FailureKind::Offline
                && dropped_connection_text(&report.to_string().to_ascii_lowercase()),
        };
    }
    let text = from_text(&format!("{error:#}"));
    UserFailure {
        kind,
        connection_lost: kind == FailureKind::Offline
            && (text.connection_lost || error.chain().any(cause_dropped_connection)),
        ..text
    }
}

pub(super) fn from_text(text: &str) -> UserFailure {
    let lower = text.to_ascii_lowercase();
    let kind = kind_of_text(&lower);
    UserFailure {
        kind,
        provider: provider_of_text(&lower),
        model: None,
        retry_after: None,
        detail: one_line(&strip_markers(text)),
        connection_lost: kind == FailureKind::Offline && dropped_connection_text(&lower),
    }
}

/// Internal routing markers say nothing to the user.
fn strip_markers(text: &str) -> String {
    [
        "PROVIDER_RESPONSE_INVALID:",
        "PROVIDER_TRANSPORT_UNAVAILABLE:",
        "EMPTY_MODEL_RESPONSE:",
        "PROVIDER_REQUEST_LIMIT:",
        "MODEL_UNAVAILABLE:",
    ]
    .into_iter()
    .fold(text.to_string(), |text, marker| text.replace(marker, ""))
}
