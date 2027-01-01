//! Shared helper for OpenAI-compatible `/chat/completions` providers.
//!
//! Several providers (Groq, OpenRouter, ...) hit the same OpenAI-style
//! endpoint with the same POST + SSE streaming loop and the same non-streaming
//! parse. This module centralizes that core so the per-provider functions stay
//! thin wrappers that only build their payload + provider-specific preamble.

use crate::api::client::provider_connection::finish_stream;
use crate::api::client::{UREQ_RESPONSE_AGENT, with_stream_limits};
use crate::gui::locale::LocaleText;
use anyhow::Result;
use std::io::{BufRead, BufReader, Read};
use std::sync::{Arc, atomic::AtomicBool};
use ureq::http::HeaderMap;

const MAX_PROVIDER_ERROR_BODY_BYTES: u64 = 8 * 1024;
const MAX_PROVIDER_ERROR_MESSAGE_CHARS: usize = 1_024;

mod completion;
pub use completion::parse_chat_completion;

/// POST to an OpenAI-compatible `/chat/completions` endpoint and stream (or
/// parse) the response, invoking `on_chunk` for each piece of content.
///
/// * `endpoint` — full chat-completions URL.
/// * `api_key` — bearer token sent as `Authorization: Bearer <key>`.
/// * `payload` — the provider-native request body.
/// * `streaming` — request + consume an SSE stream when `true`.
/// * `reasoning_fallback` — when `true`, treat a content-less leading chunk as
///   "thinking" even without an explicit `reasoning` delta.
/// * `ui_language` — locale for the "thinking" indicator string.
/// * `cancel_token` — cooperative cancellation flag.
/// * `error_label` — prefix used in non-auth error messages.
/// * `credential_provider` — the provider key; when set, an HTTP 401 becomes
///   `INVALID_API_KEY:<provider>` so the notice names the key to fix, and
///   other failures carry a typed report naming the provider. A 403 is not
///   a key verdict here: OpenRouter answers it for moderation and spending
///   limits, NVIDIA for models outside the plan.
/// * `on_headers` — invoked with the response headers right after the POST
///   succeeds (used to record rate-limit usage).
/// * `on_chunk` — invoked with each content chunk / thinking indicator.
#[allow(clippy::too_many_arguments)]
pub fn stream_openai_compat_payload<F, H>(
    endpoint: &str,
    api_key: &str,
    payload: serde_json::Value,
    streaming: bool,
    reasoning_fallback: bool,
    ui_language: &str,
    cancel_token: &Option<Arc<AtomicBool>>,
    request_timeout: Option<crate::api::client::RequestTimeouts>,
    error_label: &str,
    credential_provider: Option<&'static str>,
    on_headers: H,
    on_chunk: &mut F,
) -> Result<String>
where
    F: FnMut(&str) + ?Sized,
    H: FnOnce(&HeaderMap),
{
    let mut on_headers = Some(on_headers);
    let mut headers_cb = |headers: &HeaderMap| {
        if let Some(cb) = on_headers.take() {
            cb(headers);
        }
    };
    stream_openai_compat_payload_dyn(
        endpoint,
        api_key,
        payload,
        streaming,
        reasoning_fallback,
        ui_language,
        cancel_token,
        request_timeout,
        error_label,
        credential_provider,
        &mut headers_cb,
        &mut |chunk| on_chunk(chunk),
    )
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn stream_openai_compat_payload_dyn(
    endpoint: &str,
    api_key: &str,
    payload: serde_json::Value,
    streaming: bool,
    reasoning_fallback: bool,
    ui_language: &str,
    cancel_token: &Option<Arc<AtomicBool>>,
    request_timeout: Option<crate::api::client::RequestTimeouts>,
    error_label: &str,
    credential_provider: Option<&'static str>,
    on_headers: &mut dyn FnMut(&HeaderMap),
    on_chunk: &mut dyn FnMut(&str),
) -> Result<String> {
    let _deadline = crate::api::client::first_token::FirstTokenGuard::new(
        streaming,
        request_timeout,
        cancel_token,
    );
    // Streaming responses use a first-output deadline without
    // a whole-response cap; unary calls use their workload-derived hard budget.
    let mut request = UREQ_RESPONSE_AGENT
        .post(endpoint)
        .header("Authorization", &format!("Bearer {}", api_key))
        .header("Content-Type", "application/json");
    if streaming {
        request = with_stream_limits(request);
    }
    let request = crate::api::client::with_request_timeouts(request, request_timeout);
    let resp = request.send(serde_json::to_vec(&payload)?).map_err(|e| {
        anyhow::anyhow!(crate::api::client::transport_error_message(error_label, &e))
    })?;

    on_headers(resp.headers());
    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        if let Some(error) = credential_error(credential_provider, status) {
            return Err(error);
        }
        let mut body = String::new();
        let _ = resp
            .into_body()
            .into_reader()
            .take(MAX_PROVIDER_ERROR_BODY_BYTES)
            .read_to_string(&mut body);
        return Err(provider_error(
            credential_provider,
            error_label,
            status,
            &body,
        ));
    }

    let full_content;

    if streaming {
        let mut reader = BufReader::new(resp.into_body().into_reader());
        let mut thinking_shown = false;
        let mut content_started = false;
        let locale = LocaleText::get(ui_language);

        full_content =
            completion::consume_stream(&mut reader, cancel_token, |content, reasoning| {
                if (!reasoning.is_empty() || reasoning_fallback)
                    && !content_started
                    && !thinking_shown
                {
                    on_chunk(locale.global_settings.model_thinking);
                    thinking_shown = true;
                }
                if !content.is_empty() {
                    if !content_started && thinking_shown {
                        on_chunk(&format!("{}{}", crate::api::WIPE_SIGNAL, content));
                    } else {
                        on_chunk(content);
                    }
                    content_started = true;
                }
            })?;
        finish_stream(reader);
    } else {
        let root: serde_json::Value = resp.into_body().read_json().map_err(|e| {
            anyhow::anyhow!(
                "PROVIDER_RESPONSE_INVALID:Malformed provider completion: {}",
                e
            )
        })?;
        full_content = parse_chat_completion(&root)?;
        on_chunk(&full_content);
    }

    Ok(full_content)
}

fn credential_error(provider: Option<&str>, status: u16) -> Option<anyhow::Error> {
    let provider = provider?;
    (status == 401).then(|| anyhow::anyhow!("INVALID_API_KEY:{provider}"))
}

/// The provider's reason and machine code (`insufficient_quota`,
/// `context_length_exceeded`, ...) as a typed report under the one-line text.
fn provider_error(
    provider: Option<&'static str>,
    label: &str,
    status: u16,
    body: &str,
) -> anyhow::Error {
    let message = provider_error_message(status, body);
    let code = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|root| {
            let code = root.pointer("/error/code")?;
            code.as_str()
                .map(str::to_owned)
                .or_else(|| code.as_u64().map(|value| value.to_string()))
        });
    crate::user_failure::ProviderError {
        provider,
        http_status: Some(status),
        status: None,
        code,
        close_code: None,
        message: message.clone(),
    }
    .into_error(format!("{label} HTTP {status}: {message}"))
}

fn provider_error_message(status: u16, body: &str) -> String {
    let parsed = serde_json::from_str::<serde_json::Value>(body).ok();
    let message = parsed
        .as_ref()
        .and_then(|root| {
            ["/error/message", "/message", "/detail", "/error"]
                .into_iter()
                .find_map(|pointer| root.pointer(pointer).and_then(serde_json::Value::as_str))
        })
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| {
            let body = body.trim();
            if body.is_empty() {
                "request failed"
            } else {
                body
            }
        });
    let normalized = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = normalized.chars();
    let mut bounded = chars
        .by_ref()
        .take(MAX_PROVIDER_ERROR_MESSAGE_CHARS)
        .collect::<String>();
    if chars.next().is_some() {
        bounded.push('…');
    }
    if bounded.is_empty() {
        format!("request failed with status {status}")
    } else {
        bounded
    }
}

/// Consume an OpenAI-compatible *streaming* chat response, appending each
/// `delta.content` chunk to a string (forwarded via `on_chunk`) until `[DONE]`,
/// honoring `cancel_token`. Returns the accumulated content. This is the simple
/// content-only loop shared by the Groq translate / vision / refine paths; the
/// reasoning/thinking-aware variant is built into [`stream_openai_compat_payload`].
pub fn consume_content_stream<R, F>(
    reader: R,
    cancel_token: &Option<Arc<AtomicBool>>,
    on_chunk: &mut F,
) -> Result<String>
where
    R: BufRead,
    F: FnMut(&str) + ?Sized,
{
    completion::consume_stream(reader, cancel_token, |content, _| {
        if !content.is_empty() {
            on_chunk(content);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{credential_error, provider_error_message};

    #[test]
    fn credential_errors_name_the_provider_whose_key_failed() {
        let error = credential_error(Some("nvidia"), 401).unwrap().to_string();
        assert_eq!(error, "INVALID_API_KEY:nvidia");
        let message = crate::credential_error::message(&error, "en").unwrap();
        assert!(!message.contains("API API"), "{message}");
        assert_ne!(crate::credential_error::provider_name(&error), "API");
        assert!(credential_error(Some("openrouter"), 403).is_none());
        assert!(credential_error(Some("openrouter"), 429).is_none());
        assert!(credential_error(None, 401).is_none());
    }

    #[test]
    fn provider_failures_keep_their_code_and_meaning() {
        use crate::user_failure::{FailureKind, UserFailure};
        let classify = |status, body: &str| {
            UserFailure::from_error(&super::provider_error(
                Some("openrouter"),
                "OpenRouter API Error",
                status,
                body,
            ))
        };
        let quota = classify(
            429,
            r#"{"error":{"message":"You exceeded your current quota","code":"insufficient_quota"}}"#,
        );
        assert_eq!(quota.kind, FailureKind::QuotaExhausted);
        assert_eq!(quota.provider.as_deref(), Some("openrouter"));
        let flagged = classify(
            403,
            r#"{"error":{"message":"Your input was flagged for "harassment"","code":403}}"#,
        );
        assert_eq!(flagged.kind, FailureKind::ContentBlocked);
        let spending = classify(
            403,
            r#"{"error":{"message":"Key limit exceeded: spending limit reached","code":403}}"#,
        );
        assert_eq!(spending.kind, FailureKind::QuotaExhausted);
        let context = classify(
            400,
            r#"{"error":{"message":"too long","code":"context_length_exceeded"}}"#,
        );
        assert_eq!(context.kind, FailureKind::InputTooLarge);
    }

    #[test]
    fn content_stream_reports_errors_and_reasoning_only_responses() {
        let parse = |text: &str| {
            super::consume_content_stream(std::io::Cursor::new(text.as_bytes()), &None, &mut |_| {})
        };
        assert!(
            parse("data: {\"error\":{\"message\":\"completion budget exhausted\"}}\n")
                .unwrap_err()
                .to_string()
                .contains("budget exhausted")
        );
        assert!(parse("data: {\"choices\":[{\"delta\":{\"reasoning\":\"internal\"}}]}\n").is_err());
        assert!(
            parse("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n").is_err()
        );
        assert_eq!(
            parse("data: {\"choices\":[{\"delta\":{\"content\":\"result\"}}]}\n\ndata: [DONE]\n\n")
                .unwrap(),
            "result"
        );
    }

    #[test]
    fn structured_provider_errors_expose_the_bounded_reason() {
        assert_eq!(
            provider_error_message(
                400,
                r#"{"error":{"message":"unsupported request field","type":"invalid_request"}}"#,
            ),
            "unsupported request field"
        );
    }

    #[test]
    fn plain_provider_errors_are_flattened_and_bounded() {
        assert_eq!(
            provider_error_message(413, " payload\n too\tlarge "),
            "payload too large"
        );
        assert!(
            provider_error_message(500, &"x".repeat(2_000))
                .chars()
                .count()
                <= 1_025
        );
        assert_eq!(provider_error_message(503, ""), "request failed");
    }
}
