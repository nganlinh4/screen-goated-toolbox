//! Shared helper for the Gemini (Google) `generateContent` REST path.
//!
//! The translate / refine / vision flows all build the same URL, inject the
//! same thinking config, POST with `x-goog-api-key`, and run
//! the same thinking-aware SSE loop (plus the same thought-filtered
//! non-streaming parse). This module centralizes that so callers only have to
//! supply the `parts` array (text, text+image, ...) and their error labeling.

use crate::api::client::{UREQ_RESPONSE_AGENT, with_stream_limits};
use crate::api::gemini_live::setup::MediaResolution;
use crate::gui::locale::LocaleText;
use anyhow::Result;
use std::io::{BufReader, Read};

mod completion;
pub(crate) use completion::NoOutputContent;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_GEMINI_ERROR_BODY_BYTES: u64 = 8 * 1024;
const MAX_GEMINI_ERROR_CHARS: usize = 2_048;
const MAX_GEMINI_RETRIES: usize = 2;
const MAX_GEMINI_RETRY_DELAY: Duration = Duration::from_secs(8);

pub struct GeminiGenerateRequest<'a> {
    pub parts: serde_json::Value,
    pub model: &'a str,
    pub api_key: &'a str,
    pub streaming: bool,
    pub ui_language: &'a str,
    pub cancel_token: &'a Option<Arc<AtomicBool>>,
    pub error_label: Option<&'a str>,
    pub request_timeout: Option<crate::api::client::RequestTimeouts>,
    pub response_schema: Option<&'a serde_json::Value>,
    pub audio_transcription_config: Option<&'a serde_json::Value>,
    pub media_resolution: Option<MediaResolution>,
    pub enable_google_search: bool,
    /// Overrides how much the model thinks by default.
    pub thinking_level: Option<&'a str>,
    pub retry_observer: Option<&'a mut dyn FnMut(Duration)>,
}

pub(crate) struct GeminiGenerateOutput {
    pub content: String,
    pub sources: super::search_sources::SearchSources,
    #[cfg(test)]
    pub usage_metadata: Option<serde_json::Value>,
}

/// Build the `generateContent` URL for `model`, selecting the SSE streaming
/// variant when `streaming` is `true`.
pub fn gemini_content_url(model: &str, streaming: bool) -> String {
    if streaming {
        format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?alt=sse",
            model
        )
    } else {
        format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
            model
        )
    }
}

/// POST a Gemini `generateContent` request whose user content is `parts`, then
/// stream (or parse) the thinking-aware response, invoking `on_chunk`.
///
/// * `on_chunk` — invoked with each content chunk / thinking indicator.
pub fn stream_gemini_generate<F>(
    request: GeminiGenerateRequest<'_>,
    on_chunk: &mut F,
) -> Result<String>
where
    F: FnMut(&str) + ?Sized,
{
    Ok(stream_gemini_generate_detailed_dyn(request, &mut |chunk| on_chunk(chunk))?.content)
}

pub(crate) fn stream_gemini_generate_detailed<F>(
    request: GeminiGenerateRequest<'_>,
    on_chunk: &mut F,
) -> Result<GeminiGenerateOutput>
where
    F: FnMut(&str) + ?Sized,
{
    stream_gemini_generate_detailed_dyn(request, &mut |chunk| on_chunk(chunk))
}

#[inline(never)]
fn stream_gemini_generate_detailed_dyn(
    request: GeminiGenerateRequest<'_>,
    on_chunk: &mut dyn FnMut(&str),
) -> Result<GeminiGenerateOutput> {
    let GeminiGenerateRequest {
        parts,
        model,
        api_key,
        streaming,
        ui_language,
        cancel_token,
        error_label,
        request_timeout,
        response_schema,
        audio_transcription_config,
        media_resolution,
        enable_google_search,
        thinking_level,
        mut retry_observer,
    } = request;
    anyhow::ensure!(
        !cancel_token
            .as_ref()
            .is_some_and(|token| token.load(Ordering::Relaxed)),
        "Cancelled"
    );
    let _deadline = crate::api::client::first_token::FirstTokenGuard::new(
        streaming || audio_transcription_config.is_some(),
        request_timeout,
        cancel_token,
    );
    let url = gemini_content_url(model, streaming);

    let mut payload = gemini_payload(
        parts,
        model,
        response_schema,
        media_resolution,
        enable_google_search,
        audio_transcription_config,
    );
    if let Some(level) = thinking_level {
        think_at(&mut payload, level);
    }

    // Optional provider tools are deliberately absent. Supporting a tool is a
    // capability, not consent to invoke its separate quota/cost on every request.
    // A caller that needs grounding must use an explicit tool-aware request path.
    let mut retry_attempt = 0;
    let resp = loop {
        let mut request = UREQ_RESPONSE_AGENT
            .post(&url)
            .header("x-goog-api-key", api_key);
        if streaming {
            request = with_stream_limits(request);
        }
        let response = crate::api::client::with_request_timeouts(request, request_timeout)
            .send_json(&payload)
            .map_err(|error| {
                labeled_error(
                    error_label,
                    crate::api::client::transport_error_message("transport error", &error),
                )
            })?;
        let status = response.status().as_u16();
        if response.status().is_success() {
            break response;
        }
        // Gemini answers 403 for keys it rejects and for access a valid key
        // lacks (a restricted key, a model outside the plan); only the key's
        // own reasons blame the key.
        if status == 401 {
            return Err(anyhow::anyhow!("INVALID_API_KEY:gemini"));
        }

        let header_delay = retry_after_seconds(response.headers());
        let body = read_error_body(response);
        let error = GeminiHttpError::parse(status, &body, header_delay);
        if error.is_invalid_api_key() {
            return Err(anyhow::anyhow!("INVALID_API_KEY:gemini"));
        }
        if response_schema.is_some() && error.rejects_response_schema() {
            return Err(anyhow::anyhow!(
                "STRUCTURED_OUTPUT_REJECTED:google:{}",
                error.display()
            ));
        }
        if error.retryable()
            && crate::api::client::retry_policy::provider_retries_allowed()
            && retry_attempt < MAX_GEMINI_RETRIES
            && error
                .retry_after
                .is_none_or(|delay| delay <= MAX_GEMINI_RETRY_DELAY)
        {
            let delay = gemini_retry_delay(retry_attempt, error.retry_after);
            if let Some(observer) = retry_observer.as_deref_mut() {
                observer(delay);
            }
            crate::log_info!(
                "[Gemini] transient HTTP {} for model={}; retry {}/{} in {}ms",
                status,
                model,
                retry_attempt + 1,
                MAX_GEMINI_RETRIES,
                delay.as_millis()
            );
            if !wait_for_retry(delay, cancel_token) {
                return Err(anyhow::anyhow!("Cancelled"));
            }
            retry_attempt += 1;
            continue;
        }
        return Err(error.into_error(error_label));
    };

    if streaming {
        let mut full_content = String::new();
        let mut thinking_shown = false;
        let mut content_started = false;
        let locale = LocaleText::get(ui_language);
        completion::consume(
            BufReader::new(resp.into_body().into_reader()),
            cancel_token,
            |text, thought| {
                if thought && !thinking_shown && !content_started {
                    on_chunk(locale.global_settings.model_thinking);
                    thinking_shown = true;
                }
                if !text.is_empty() {
                    full_content.push_str(text);
                    if !content_started && thinking_shown {
                        on_chunk(&format!("{}{}", crate::api::WIPE_SIGNAL, full_content));
                    } else {
                        on_chunk(text);
                    }
                    content_started = true;
                }
            },
        )
    } else {
        let root: serde_json::Value = resp.into_body().read_json().map_err(|e| {
            anyhow::anyhow!("PROVIDER_RESPONSE_INVALID:Malformed provider response: {e}")
        })?;
        let result = completion::parse(&root)?;
        anyhow::ensure!(
            !cancel_token
                .as_ref()
                .is_some_and(|token| token.load(Ordering::Relaxed)),
            "Cancelled"
        );
        on_chunk(&result.content);
        Ok(result)
    }
}

/// Only an endpoint that takes levels gets another one.
fn think_at(payload: &mut serde_json::Value, level: &str) {
    if let Some(own) = payload.pointer_mut("/generationConfig/thinkingConfig/thinkingLevel") {
        *own = level.into();
    }
}

fn gemini_payload(
    parts: serde_json::Value,
    model: &str,
    response_schema: Option<&serde_json::Value>,
    media_resolution: Option<MediaResolution>,
    enable_google_search: bool,
    audio_transcription_config: Option<&serde_json::Value>,
) -> serde_json::Value {
    let mut payload = serde_json::json!({
        "contents": [{
            "role": "user",
            "parts": parts
        }]
    });
    if enable_google_search {
        payload["tools"] = serde_json::json!([{"google_search": {}}]);
    }
    let mut gen_config = serde_json::Map::new();
    if let Some(config) = audio_transcription_config {
        gen_config.insert("audioTranscriptionConfig".to_string(), config.clone());
    }
    if audio_transcription_config.is_none()
        && let Some(thinking_config) = crate::api::gemini_thinking_config(model)
    {
        gen_config.insert("thinkingConfig".to_string(), thinking_config);
    }
    if let Some(resolution) = media_resolution {
        gen_config.insert(
            "mediaResolution".to_string(),
            serde_json::json!(resolution.api_value()),
        );
    }
    // Structured output is opt-in twice: the caller supplies a schema and the
    // catalog confirms that the exact endpoint supports constrained decoding.
    if let Some(schema) = response_schema
        && crate::model_config::vision_request_profile("google", model).structured_output
            == crate::model_config::StructuredOutputPolicy::StrictJsonSchema
    {
        gen_config.insert(
            "responseMimeType".to_string(),
            serde_json::json!("application/json"),
        );
        gen_config.insert(
            "responseJsonSchema".to_string(),
            super::gemini_schema::response_json_schema(schema),
        );
    }
    if !gen_config.is_empty() {
        payload["generationConfig"] = serde_json::Value::Object(gen_config);
    }
    payload
}

#[derive(Debug)]
struct GeminiHttpError {
    status: u16,
    api_status: Option<String>,
    message: String,
    details: Option<String>,
    reasons: Vec<String>,
    fields: Vec<String>,
    retry_after: Option<Duration>,
}

/// `google.rpc.ErrorInfo` reasons that identify the credential itself.
const INVALID_KEY_REASONS: [&str; 2] = ["API_KEY_INVALID", "API_KEY_EXPIRED"];

impl GeminiHttpError {
    fn parse(status: u16, body: &str, header_delay: Option<Duration>) -> Self {
        let root = serde_json::from_str::<serde_json::Value>(body).ok();
        let error = root.as_ref().and_then(|value| value.get("error"));
        let api_status = error
            .and_then(|value| value.get("status"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        let message = error
            .and_then(|value| value.get("message"))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                if body.trim().is_empty() {
                    "empty provider error"
                } else {
                    body
                }
            })
            .to_string();
        let details_value = error.and_then(|value| value.get("details"));
        let retry_after = header_delay.or_else(|| retry_delay_from_details(details_value));
        let details = details_value
            .filter(|value| !value.is_null())
            .and_then(|value| serde_json::to_string(value).ok());
        let detail_items = details_value
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let reasons = detail_items
            .iter()
            .filter_map(|detail| detail.get("reason")?.as_str())
            .map(str::to_string)
            .collect();
        let fields = detail_items
            .iter()
            .filter_map(|detail| detail.get("fieldViolations")?.as_array())
            .flatten()
            .filter_map(|violation| violation.get("field")?.as_str())
            .map(str::to_string)
            .collect();
        Self {
            status,
            api_status,
            message,
            details,
            reasons,
            fields,
            retry_after,
        }
    }

    fn is_invalid_api_key(&self) -> bool {
        self.reasons
            .iter()
            .any(|reason| INVALID_KEY_REASONS.contains(&reason.as_str()))
    }

    /// A 400 is a structured-output rejection only when the provider points at
    /// the response schema; other invalid arguments keep their own meaning.
    fn rejects_response_schema(&self) -> bool {
        fn names_schema(text: &str) -> bool {
            let normalized: String = text
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            normalized.contains("responseschema") || normalized.contains("responsejsonschema")
        }
        self.status == 400
            && !self.is_invalid_api_key()
            && (self.fields.iter().any(|field| names_schema(field)) || names_schema(&self.message))
    }

    /// A transient status whose cause can clear while we wait: not a used-up
    /// balance or a plan with no allowance for the model.
    fn retryable(&self) -> bool {
        matches!(self.status, 429 | 500 | 502 | 503 | 504)
            && crate::retry_model_chain::ChainFailure::of_text(&self.display()).reopens_by_itself()
    }

    /// The typed report under the familiar one-line text callers and logs read.
    fn into_error(self, label: Option<&str>) -> anyhow::Error {
        let display = self.display();
        let summary = match label {
            Some(label) => format!("{label}: {display}"),
            None => display,
        };
        crate::user_failure::ProviderError {
            provider: Some("google"),
            http_status: Some(self.status),
            status: self.api_status,
            code: self.reasons.into_iter().next(),
            close_code: None,
            message: self.message,
        }
        .into_error(summary)
    }

    fn display(&self) -> String {
        let mut output = format!("Gemini API HTTP {}", self.status);
        if let Some(status) = &self.api_status {
            output.push(' ');
            output.push_str(status);
        }
        output.push_str(": ");
        output.push_str(&self.message);
        if let Some(delay) = self.retry_after {
            output.push_str(&format!("; retry_after_ms={}", delay.as_millis()));
        }
        if let Some(details) = &self.details {
            output.push_str("; details=");
            output.push_str(details);
        }
        truncate_chars(output, MAX_GEMINI_ERROR_CHARS)
    }
}

fn labeled_error(label: Option<&str>, message: String) -> anyhow::Error {
    match label {
        Some(label) => anyhow::anyhow!("{label}: {message}"),
        None => anyhow::anyhow!(message),
    }
}

fn read_error_body(response: ureq::http::Response<ureq::Body>) -> String {
    let mut body = String::new();
    let _ = response
        .into_body()
        .into_reader()
        .take(MAX_GEMINI_ERROR_BODY_BYTES)
        .read_to_string(&mut body);
    body
}

fn retry_after_seconds(headers: &ureq::http::HeaderMap) -> Option<Duration> {
    let seconds = headers
        .get("retry-after")?
        .to_str()
        .ok()?
        .parse::<f64>()
        .ok()?;
    (seconds.is_finite() && seconds >= 0.0).then(|| Duration::from_secs_f64(seconds))
}

fn retry_delay_from_details(details: Option<&serde_json::Value>) -> Option<Duration> {
    let values = details?.as_array()?;
    values.iter().find_map(|detail| {
        let seconds = detail
            .get("retryDelay")?
            .as_str()?
            .strip_suffix('s')?
            .parse::<f64>()
            .ok()?;
        (seconds.is_finite() && seconds >= 0.0).then(|| Duration::from_secs_f64(seconds))
    })
}

fn gemini_retry_delay(attempt: usize, requested: Option<Duration>) -> Duration {
    if let Some(delay) = requested {
        return delay.min(MAX_GEMINI_RETRY_DELAY);
    }
    let base_ms = 1_000_u64.saturating_mul(1_u64 << attempt.min(3));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos() as u64)
        .unwrap_or(0);
    let jitter_ms = nanos % (base_ms / 2 + 1);
    Duration::from_millis((base_ms + jitter_ms).min(MAX_GEMINI_RETRY_DELAY.as_millis() as u64))
}

fn wait_for_retry(delay: Duration, cancel_token: &Option<Arc<AtomicBool>>) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < delay {
        if cancel_token
            .as_ref()
            .is_some_and(|token| token.load(Ordering::Relaxed))
        {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50).min(delay.saturating_sub(started.elapsed())));
    }
    true
}

fn truncate_chars(value: String, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value;
    }
    value.chars().take(max_chars).collect::<String>() + "…"
}

#[cfg(test)]
mod tests;
