//! Shared state + facade for the WRY TTS Playground runtime.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock, Mutex};

use crate::config::TtsMethod;
use crate::gui::locale::LocaleText;

pub(super) use super::runtime_library::{
    cache_get, clear_recent, delete_recent, hydrate_recent_once,
};

pub(super) static CANCEL_FLAG: LazyLock<Mutex<Option<Arc<AtomicBool>>>> =
    LazyLock::new(|| Mutex::new(None));

pub(super) static PLAYBACK_TIMER: LazyLock<Mutex<Option<PlaybackTimer>>> =
    LazyLock::new(|| Mutex::new(None));
pub(super) static MIC_SESSION: LazyLock<Mutex<Option<MicSession>>> =
    LazyLock::new(|| Mutex::new(None));

pub(super) struct MicSession {
    pub(super) samples: Arc<Mutex<Vec<i16>>>,
    pub(super) stop_flag: Arc<AtomicBool>,
    pub(super) _stream: cpal::Stream,
}

// SAFETY: cpal marks every Stream !Send for portability. On Windows (WASAPI) the
// stream is a handle to its own audio thread, and dropping it from another
// thread only signals and joins that thread. MicSession lives in a Mutex, so
// it never needs Sync.
unsafe impl Send for MicSession {}

#[derive(Clone)]
pub(super) struct PlaybackTimer {
    pub(super) progress: Arc<crate::api::tts::manager::PlaybackProgress>,
    pub(super) start_sample: usize,
    pub(super) sample_rate: u32,
    pub(super) total_samples: usize,
}

pub(super) use super::runtime_clips::{download_wav, play_recent, start_mp3_export};
pub(super) use super::runtime_generation::{cancel_generation, clear_current, start_generation};
pub(super) use super::runtime_playback::{pause, play, replay, seek, stop, tick_position};
pub(super) use super::runtime_sources::{
    pick_source_audio, preview_voice, reset_provider, start_mic_recording, stop_mic_recording,
};

pub(super) fn playground_text() -> crate::gui::locale::TtsPlaygroundLocaleText {
    LocaleText::get(&super::current_ui_language()).tts_playground
}

/// "What failed. Cause" for a save on this computer: the disk, a file in
/// use, or what to do; the raw error goes to the log.
pub(super) fn local_failure_line(title: &str, error: &str) -> String {
    crate::log_info!("[TTS Playground] {title}: {error}");
    let hint = crate::user_failure::UserFailure::from_text(error)
        .local_hint(&super::current_ui_language());
    crate::user_failure::join_sentence(title, &hint)
}

pub(super) fn next_clip_id() -> Result<String, String> {
    let mut random = [0_u8; 16];
    getrandom::fill(&mut random)
        .map_err(|error| format!("could not create a clip identity: {error}"))?;
    Ok(format!("clip-{}", u128::from_le_bytes(random)))
}

pub(super) fn describe_voice(method: TtsMethod) -> String {
    let Ok(app) = crate::APP.lock() else {
        return "TTS".to_string();
    };
    let pg = &app.config.tts_playground;
    match method {
        TtsMethod::GeminiLive => pg.gemini_voice.clone(),
        TtsMethod::EdgeTTS => pg.edge_voice.clone(),
        TtsMethod::GoogleTranslate => "Google Translate".to_string(),
    }
}

pub(super) fn sanitize(label: &str) -> String {
    label
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect()
}

pub(super) fn random_preview_text(text: &LocaleText, speaker_name: &str) -> String {
    text.tts_settings
        .tts_preview_texts
        .first()
        .map(|template| template.replace("{}", speaker_name))
        .unwrap_or_else(|| format!("Hello, I am {speaker_name}. This is a voice preview."))
}

#[cfg(test)]
mod clip_id_tests {
    #[test]
    fn generated_clip_ids_are_distinct_and_supported_by_the_clip_store() {
        let mut ids = std::collections::HashSet::new();
        for _ in 0..1000 {
            let id = super::next_clip_id().unwrap();
            assert!(id.strip_prefix("clip-").unwrap().parse::<u128>().is_ok());
            assert!(ids.insert(id));
        }
    }
}
