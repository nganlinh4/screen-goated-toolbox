//! Which models take over a recording, and how long each may stay silent.

use std::collections::HashSet;
use std::time::Duration;

use super::{RetryOrder, model_latency_ms, provider_is_available};
use crate::api::client::RequestTimeouts;
use crate::config::Config;
use crate::model_config::{
    AUDIO_INSTRUCTION_MODEL_CHAIN_IDS, AUDIO_TRANSCRIPTION_MODEL_CHAIN_IDS, ModelConfig, ModelType,
    get_model_by_id, is_gemini_live_translate_model_id, model_is_non_llm,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const MIN_SILENCE_MS: u64 = 10_000;
const SILENCE_LATENCY_MULTIPLIER: u64 = 3;
/// 16 kHz mono PCM: one tenth of the recording's duration.
const WAV_BYTES_PER_SILENCE_MS: u64 = 320;

/// The models that do the same job as the chosen one. A transcriber is only
/// replaced by a transcriber, and a model that follows the block's instruction
/// only by another such model.
pub(crate) struct AudioRetryOrder(&'static [&'static str]);

impl AudioRetryOrder {
    /// `None` when no other model does the chosen model's job, and for a saved
    /// model that is unknown or takes no audio: it is never redirected.
    pub(crate) fn for_model(chosen_id: &str) -> Option<Self> {
        let chosen = get_model_by_id(chosen_id)?;
        if chosen.model_type != ModelType::Audio || is_gemini_live_translate_model_id(chosen_id) {
            None
        } else if model_is_non_llm(chosen_id) {
            Some(Self(AUDIO_TRANSCRIPTION_MODEL_CHAIN_IDS))
        } else {
            Some(Self(AUDIO_INSTRUCTION_MODEL_CHAIN_IDS))
        }
    }
}

impl RetryOrder for AudioRetryOrder {
    fn next(
        &self,
        current: &str,
        failed: &[String],
        blocked: &HashSet<String>,
        _search_enabled: bool,
        config: &Config,
    ) -> Option<ModelConfig> {
        self.0
            .iter()
            .filter(|id| **id != current && !failed.iter().any(|failed| failed == *id))
            .filter_map(|id| get_model_by_id(id))
            .find(|model| {
                !blocked.contains(&model.provider) && provider_is_available(&model.provider, config)
            })
    }
}

/// The silence allowed once the recording is uploaded. It grows with the
/// recording and the model's usual latency; a slow upload does not use it up.
pub(crate) fn audio_request_timeouts(
    model_id: &str,
    wav_bytes: usize,
    config: &Config,
) -> RequestTimeouts {
    let model = model_latency_ms(model_id, config).saturating_mul(SILENCE_LATENCY_MULTIPLIER);
    let silence = Duration::from_millis(
        MIN_SILENCE_MS
            .max(model)
            .saturating_add(wav_bytes as u64 / WAV_BYTES_PER_SILENCE_MS),
    );
    RequestTimeouts {
        connect: CONNECT_TIMEOUT,
        send: CONNECT_TIMEOUT,
        response_start: silence,
        first_token: silence,
        total: TOTAL_TIMEOUT,
    }
}

#[cfg(test)]
#[path = "audio_tests.rs"]
mod tests;
