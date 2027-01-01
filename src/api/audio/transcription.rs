//! Audio transcription APIs - Gemini, Whisper/Groq, and shared processing logic.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use base64::{Engine as _, engine::general_purpose};

use crate::api::client::RequestTimeouts;

mod audio_block;
mod compact;
mod groq;
mod live_end;
mod live_prompt;
mod live_read;
mod live_recording;
#[cfg(test)]
mod live_tests;
pub(crate) use audio_block::execute_audio_block_cancellable;

/// A recording in which the model heard nothing to write down. That is the
/// answer, not a failure: another model would only invent words for it.
#[derive(Debug)]
pub(crate) struct NoSpeech;

impl std::fmt::Display for NoSpeech {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NO_SPEECH: the recording produced no text")
    }
}

impl std::error::Error for NoSpeech {}

/// Transcribe audio through the Gemini `generateContent` REST path.
///
/// General models go through the shared Gemini helper, so the upload gets the
/// same first-token/idle deadlines, cancellation, transient-HTTP retry and
/// completion validation (finish reason, error events, every part) as text and
/// vision requests. Dedicated transcription keeps its unary endpoint and
/// explicit `audioTranscriptionConfig` while using the same completion parser.
fn transcribe_audio_gemini(
    gemini_api_key: &str,
    prompt: String,
    model: &str,
    wav_data: &[u8],
    timeouts: RequestTimeouts,
    cancel_token: Option<Arc<AtomicBool>>,
) -> Result<String> {
    if gemini_api_key.trim().is_empty() {
        return Err(anyhow::anyhow!("NO_API_KEY:google"));
    }

    let audio = compact::upload(wav_data);
    let b64_audio = general_purpose::STANDARD.encode(&audio.bytes);
    ensure_inline_request_fits(b64_audio.len() + prompt.len())?;
    let audio_part = serde_json::json!({
        "inline_data": {"mime_type": audio.media_type, "data": b64_audio}
    });
    if model == crate::model_config::GEMINI_TRANSCRIBE_BATCH_API_MODEL {
        return transcribe_with_dedicated_model(
            gemini_api_key,
            model,
            audio_part,
            timeouts,
            cancel_token,
        );
    }

    let ui_language = crate::APP.lock().unwrap().config.ui_language.clone();
    crate::api::gemini_generate::stream_gemini_generate(
        crate::api::gemini_generate::GeminiGenerateRequest {
            parts: serde_json::json!([{"text": prompt}, audio_part]),
            model,
            api_key: gemini_api_key,
            streaming: true,
            ui_language: &ui_language,
            cancel_token: &cancel_token,
            error_label: Some("Gemini Audio"),
            request_timeout: Some(timeouts),
            response_schema: None,
            audio_transcription_config: None,
            media_resolution: None,
            enable_google_search: false,
            thinking_level: None,
            retry_observer: None,
        },
        &mut |_| {},
    )
}

/// Gemini refuses inline requests over 20 MB; saying so before uploading
/// spares the user a long upload that can only fail.
const GEMINI_INLINE_REQUEST_LIMIT: usize = 20 * 1024 * 1024;

fn ensure_inline_request_fits(encoded_bytes: usize) -> Result<()> {
    if encoded_bytes <= GEMINI_INLINE_REQUEST_LIMIT {
        return Ok(());
    }
    Err(crate::user_failure::local(
        crate::user_failure::FailureKind::InputTooLarge,
        format!(
            "audio needs {:.1} MB inline; Gemini accepts up to 20 MB",
            encoded_bytes as f64 / (1024.0 * 1024.0)
        ),
    ))
}

fn transcribe_with_dedicated_model(
    gemini_api_key: &str,
    model: &str,
    audio_part: serde_json::Value,
    timeouts: RequestTimeouts,
    cancel_token: Option<Arc<AtomicBool>>,
) -> Result<String> {
    let vocabulary = crate::APP
        .lock()
        .unwrap()
        .config
        .realtime_custom_vocabulary
        .clone();
    let transcription_config = serde_json::json!({
        "languageCodes": [],
        "mode": "SMART",
        "customVocabulary": vocabulary,
    });
    let ui_language = crate::APP.lock().unwrap().config.ui_language.clone();
    crate::api::gemini_generate::stream_gemini_generate(
        crate::api::gemini_generate::GeminiGenerateRequest {
            parts: serde_json::json!([audio_part]),
            model,
            api_key: gemini_api_key,
            streaming: false,
            ui_language: &ui_language,
            cancel_token: &cancel_token,
            error_label: Some("Gemini Audio API Error"),
            request_timeout: Some(timeouts),
            response_schema: None,
            audio_transcription_config: Some(&transcription_config),
            media_resolution: None,
            enable_google_search: false,
            thinking_level: None,
            retry_observer: None,
        },
        &mut |_| {},
    )
}

#[cfg(test)]
mod tests {
    use crate::user_failure::{FailureKind, failure_kind};

    #[test]
    fn inline_audio_over_the_gemini_limit_is_too_much_input() {
        assert!(super::ensure_inline_request_fits(super::GEMINI_INLINE_REQUEST_LIMIT).is_ok());
        let error =
            super::ensure_inline_request_fits(super::GEMINI_INLINE_REQUEST_LIMIT + 1).unwrap_err();
        assert_eq!(failure_kind(&error), FailureKind::InputTooLarge);
    }
}
