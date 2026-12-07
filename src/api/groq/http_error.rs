//! One mapping from a failed Groq HTTP response to the error text the retry
//! chain classifies.

/// Only a key Groq actually rejects becomes the invalid-key signal. Groq also
/// answers 403 for blocked models, regions, and restricted organizations;
/// those keep Groq's own reason so the notice does not blame a valid key.
/// Anything else keeps the output-limit prefix the chain retries on, with
/// Groq's machine code (`insufficient_quota`, ...) on the typed report.
pub(crate) fn http_error(status: u16, body: &str) -> anyhow::Error {
    let error = GroqErrorBody::parse(status, body);
    if matches!(status, 401 | 403) {
        crate::log_info!(
            "[Groq] request rejected status={status} code={} reason={}",
            error.code.as_deref().unwrap_or("-"),
            error.message
        );
    }
    if status == 401 || error.code.as_deref() == Some("invalid_api_key") {
        return anyhow::anyhow!("INVALID_API_KEY:groq");
    }
    let prefix = super::output_limit::failure_prefix(status, body);
    let summary = format!("{prefix}Groq API HTTP {status}: {}", error.message);
    crate::user_failure::ProviderError {
        provider: Some("groq"),
        http_status: Some(status),
        // A request larger than the minute's token allowance can never fit.
        status: (!prefix.is_empty()).then(|| "PROVIDER_REQUEST_LIMIT".to_string()),
        code: error.code,
        close_code: None,
        message: error.message,
    }
    .into_error(summary)
}

struct GroqErrorBody {
    code: Option<String>,
    message: String,
}

impl GroqErrorBody {
    fn parse(status: u16, body: &str) -> Self {
        let root = serde_json::from_str::<serde_json::Value>(body).ok();
        let field = |name: &str| {
            root.as_ref()
                .and_then(|root| root.pointer(&format!("/error/{name}")))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let message = field("message")
            .unwrap_or_else(|| format!("request failed with status {status}"))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(500)
            .collect();
        Self {
            code: field("code"),
            message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structured_error_keeps_bounded_provider_reason() {
        let body = serde_json::json!({
            "error": {"message": format!("payload too large: {}", "x".repeat(800))}
        })
        .to_string();
        let message = GroqErrorBody::parse(413, &body).message;
        assert!(message.starts_with("payload too large:"));
        assert_eq!(message.chars().count(), 500);
    }

    #[test]
    fn malformed_error_body_reports_only_the_status() {
        assert_eq!(
            GroqErrorBody::parse(429, "not-json").message,
            "request failed with status 429"
        );
    }

    #[test]
    fn only_a_rejected_key_is_the_invalid_key_signal() {
        let invalid_key = r#"{"error":{"message":"Invalid API Key","code":"invalid_api_key"}}"#;
        for status in [401, 403] {
            assert_eq!(
                http_error(status, invalid_key).to_string(),
                "INVALID_API_KEY:groq"
            );
        }
        assert_eq!(http_error(401, "{}").to_string(), "INVALID_API_KEY:groq");
        assert!(
            http_error(500, "not-json")
                .to_string()
                .contains("Groq API HTTP 500: request failed with status 500")
        );
    }

    #[test]
    fn the_typed_report_keeps_groqs_code_for_classification() {
        use crate::user_failure::{FailureKind, failure_kind};
        let quota = r#"{"error":{"message":"You exceeded your current quota","code":"insufficient_quota"}}"#;
        let error = http_error(429, quota);
        assert_eq!(
            error.to_string(),
            "Groq API HTTP 429: You exceeded your current quota"
        );
        assert_eq!(failure_kind(&error), FailureKind::QuotaExhausted);
        assert!(format!("{error:#}").contains("insufficient_quota"));
        let too_large = r#"{"error":{"message":"Request too large for model `x` on tokens per minute (TPM): Limit 6000, Requested 9000.","type":"tokens","code":"rate_limit_exceeded"}}"#;
        assert_eq!(
            failure_kind(&http_error(429, too_large)),
            FailureKind::InputTooLarge
        );
    }

    #[test]
    fn forbidden_request_keeps_groq_reason_instead_of_blaming_the_key() {
        let blocked = r#"{"error":{"message":"Model blocked at the organization level","type":"permissions_error","code":"model_permission_blocked_org"}}"#;
        assert_eq!(
            http_error(403, blocked).to_string(),
            "Groq API HTTP 403: Model blocked at the organization level"
        );
        assert_eq!(
            http_error(403, "<html>Access denied</html>").to_string(),
            "Groq API HTTP 403: request failed with status 403"
        );
    }
}
