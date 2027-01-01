mod gemini;
mod gemini_segments;
mod gemini_stream;
mod groq;
mod groq_diagnostics;
mod groq_request;
mod language;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::APP;
use crate::model_config::get_model_by_id;
use crate::user_failure::{FailureKind, kind_of_text};

use super::media::PreparedSubtitleMedia;
use super::types::{CompactSubtitleSegment, SubtitleGenerationMethod, SubtitleMethodCapability};

pub use self::language::{
    ends_sentence, join_word_tokens, normalize_groq_language_hint, normalize_subtitle_text,
};

pub struct SubtitleBackendProgress {
    pub completed_steps: usize,
    pub total_steps: usize,
    pub segments: Vec<CompactSubtitleSegment>,
}

pub struct SubtitleBackendRequest {
    pub media: PreparedSubtitleMedia,
    pub language_hint: Option<String>,
    pub gemini_prompt: Option<String>,
    pub groq_vocabulary: Vec<String>,
    pub cancel_token: Arc<AtomicBool>,
}

pub trait SubtitleBackend {
    fn transcribe_clip(
        &mut self,
        request: SubtitleBackendRequest,
        on_progress: &mut dyn FnMut(SubtitleBackendProgress) -> Result<(), String>,
    ) -> Result<Vec<CompactSubtitleSegment>, String>;
}

pub fn create_backend(
    method: SubtitleGenerationMethod,
) -> Result<Box<dyn SubtitleBackend>, String> {
    match method {
        SubtitleGenerationMethod::GroqWhisperAccurate => {
            Ok(Box::new(groq::GroqSubtitleBackend::new(method)?))
        }
        SubtitleGenerationMethod::GroqWhisperLargeV3Turbo => {
            Ok(Box::new(groq::GroqSubtitleBackend::new(method)?))
        }
        SubtitleGenerationMethod::Gemini3_1FlashLite => {
            Ok(Box::new(gemini::GeminiSubtitleBackend::new(method)?))
        }
        SubtitleGenerationMethod::Gemini3FlashPreview => {
            Ok(Box::new(gemini::GeminiSubtitleBackend::new(method)?))
        }
    }
}

/// Whether each method can run now. An unavailable method's reason is a
/// failure-kind code (`missing_key`, `provider_disabled`, `model_unavailable`)
/// for the frontend to word.
pub fn capabilities() -> Vec<SubtitleMethodCapability> {
    let config = APP
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .config
        .clone();
    [
        SubtitleGenerationMethod::GroqWhisperAccurate,
        SubtitleGenerationMethod::GroqWhisperLargeV3Turbo,
        SubtitleGenerationMethod::Gemini3_1FlashLite,
        SubtitleGenerationMethod::Gemini3FlashPreview,
    ]
    .into_iter()
    .map(|method| {
        let reason =
            crate::retry_model_chain::provider_preflight_skip_reason(method.provider(), &config)
                .map(|reason| kind_of_text(&reason.to_ascii_lowercase()))
                .or_else(|| {
                    get_model_by_id(subtitle_model_id(method))
                        .is_none()
                        .then_some(FailureKind::ModelUnavailable)
                });
        SubtitleMethodCapability {
            method,
            available: reason.is_none(),
            reason: reason.map(|kind| kind.code().to_string()),
        }
    })
    .collect()
}

/// The catalog model each method transcribes with.
pub(super) fn subtitle_model_id(method: SubtitleGenerationMethod) -> &'static str {
    match method {
        SubtitleGenerationMethod::GroqWhisperAccurate => "groq-whisper-large-v3-audio",
        SubtitleGenerationMethod::GroqWhisperLargeV3Turbo => "groq-whisper-large-v3-turbo-audio",
        SubtitleGenerationMethod::Gemini3_1FlashLite => "google-gemini-3-1-flash-lite-audio",
        SubtitleGenerationMethod::Gemini3FlashPreview => "google-gemini-3-flash-audio",
    }
}
