use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::api::tts::TTS_MANAGER;
use crate::api::tts::types::{TtsCollectedAudio, TtsRequestProfile};
use crate::config::TtsMethod;

use super::runtime::{
    CANCEL_FLAG, PLAYBACK_TIMER, cache_method, cache_put, describe_voice, next_clip_id,
    persist_recent, playground_text, recent_limit,
};
use super::runtime_playback::start_pcm_playback;
use super::state::{self, CurrentClip, RecentClip};

/// The failure in plain words for the playground's error line: what went
/// wrong and what to do, never the raw provider text.
fn error_text(error: &anyhow::Error) -> String {
    crate::log_info!("[TTS Playground] generation failed: {error:#}");
    let lang = super::current_ui_language();
    let failure = crate::api::tts::failure::classify(error);
    crate::overlay::utils::failure_message(
        &failure,
        &lang,
        Some(crate::api::tts::failure::feature(&lang)),
    )
}

fn generated_status(started_at: Instant) -> String {
    playground_text()
        .tts_playground_generated_fmt
        .replace("{ms}", &started_at.elapsed().as_millis().to_string())
}

/// Shows `error` on the error line and ends the generating state.
fn show_generation_error(error: &anyhow::Error) {
    let message = error_text(error);
    state::with_state(|s| {
        s.is_generating = false;
        s.error = Some(message);
        s.status.clear();
    });
}

pub(super) fn start_generation() {
    let mode = match crate::APP.lock() {
        Ok(app) => app.config.tts_playground.mode.clone(),
        Err(_) => return,
    };
    if matches!(mode, crate::config::TtsPlaygroundMode::SpeechToSpeech) {
        start_s2s_generation();
        return;
    }

    let (text, profile) = match crate::APP.lock() {
        Ok(app) => (
            app.config.tts_playground.draft_text.clone(),
            TtsRequestProfile::from(&app.config.tts_playground),
        ),
        Err(_) => return,
    };
    if text.trim().is_empty() {
        let message = playground_text().tts_playground_need_text.to_string();
        state::with_state(|s| {
            s.error = Some(message);
            s.status.clear();
        });
        state::sync_to_webview();
        return;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut slot = CANCEL_FLAG.lock().unwrap();
        if let Some(prev) = slot.take() {
            prev.store(true, Ordering::SeqCst);
        }
        *slot = Some(cancel.clone());
    }

    let generating = playground_text().tts_playground_generating.to_string();
    state::with_state(|s| {
        s.is_generating = true;
        s.error = None;
        s.status = generating;
    });
    state::sync_to_webview();

    let method = profile.method.clone();
    let voice_label = describe_voice(method.clone());
    let text_for_thread = text.clone();
    std::thread::spawn(move || {
        let started_at = Instant::now();
        let result = TTS_MANAGER.synthesize_to_wav_with_profile_cancel(
            &text_for_thread,
            profile,
            cancel.clone(),
        );
        let current = CANCEL_FLAG.lock().unwrap();
        if cancel.load(Ordering::SeqCst)
            || !current
                .as_ref()
                .is_some_and(|token| Arc::ptr_eq(token, &cancel))
        {
            return;
        }
        match result {
            Ok(audio) => {
                let Some(id) = allocate_clip_id() else { return };
                let clip = CurrentClip {
                    id: id.clone(),
                    text: text_for_thread.clone(),
                    voice_label: voice_label.clone(),
                    created_label: chrono::Local::now().format("%H:%M:%S").to_string(),
                    duration_sec: audio.duration_ms as f32 / 1000.0,
                    sample_rate: audio.sample_rate,
                };
                cache_put(id.clone(), audio.clone());
                cache_method(id.clone(), method);
                let total_samples = audio.pcm_samples.len();
                let sample_rate = audio.sample_rate;
                let recent_limit = recent_limit();
                let status = generated_status(started_at);
                state::with_state(|s| {
                    s.recent.retain(|item| item.id != id);
                    s.recent.insert(
                        0,
                        RecentClip {
                            id: clip.id.clone(),
                            text: clip.text.clone(),
                            voice_label: clip.voice_label.clone(),
                            created_label: clip.created_label.clone(),
                            duration_sec: clip.duration_sec,
                        },
                    );
                    s.recent.truncate(recent_limit);
                    s.current = Some(clip);
                    s.is_generating = false;
                    s.error = None;
                    s.status = status;
                    s.position_sec = 0.0;
                    s.is_playing = true;
                    s.paused = false;
                });
                persist_recent();
                // Kick off playback from sample 0
                start_pcm_playback(audio.pcm_samples.clone(), sample_rate, total_samples, 0);
                state::sync_to_webview();
            }
            Err(err) => {
                show_generation_error(&err);
                state::sync_to_webview();
            }
        }
    });
}

fn start_s2s_generation() {
    let (source_path, target_language, model, voice, speed) = match crate::APP.lock() {
        Ok(app) => (
            app.config
                .tts_playground
                .source_audio
                .source_audio_path
                .trim()
                .to_string(),
            app.config.realtime_target_language.clone(),
            app.config.tts_playground.gemini_model.clone(),
            app.config.tts_playground.gemini_voice.clone(),
            app.config.tts_playground.gemini_speed.clone(),
        ),
        Err(_) => return,
    };
    if source_path.is_empty() {
        let message = playground_text().tts_playground_need_source.to_string();
        state::with_state(|s| {
            s.error = Some(message);
            s.status.clear();
        });
        state::sync_to_webview();
        return;
    }
    let settings = match crate::api::realtime_audio::s2s::default_batch_settings_for_target(
        &target_language,
        &model,
        &voice,
        &speed,
    ) {
        Ok(settings) => settings,
        Err(error) => {
            let message = error_text(&error);
            state::with_state(|s| s.error = Some(message));
            state::sync_to_webview();
            return;
        }
    };

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut slot = CANCEL_FLAG.lock().unwrap();
        if let Some(prev) = slot.take() {
            prev.store(true, Ordering::SeqCst);
        }
        *slot = Some(cancel.clone());
    }
    let generating = playground_text().tts_playground_generating.to_string();
    state::with_state(|s| {
        s.is_generating = true;
        s.error = None;
        s.status = generating;
    });
    state::sync_to_webview();

    std::thread::spawn(move || {
        let started_at = Instant::now();
        let result = decode_audio_16k_mono(&source_path)
            .and_then(|samples| {
                crate::api::realtime_audio::s2s::run_gemini_live_s2s_batch(
                    samples,
                    settings,
                    cancel.clone(),
                )
            })
            .and_then(|segments| {
                let mut pcm_samples = Vec::new();
                let mut source_text = Vec::new();
                let mut target_text = Vec::new();
                for segment in segments {
                    if !segment.source_text.trim().is_empty() {
                        source_text.push(segment.source_text);
                    }
                    if !segment.target_text.trim().is_empty() {
                        target_text.push(segment.target_text);
                    }
                    pcm_samples.extend(segment.audio_pcm_24k);
                }
                anyhow::ensure!(!pcm_samples.is_empty(), "Gemini S2S returned no audio");
                let wav_data = crate::api::audio::encode_wav(&pcm_samples, 24_000, 1);
                let duration_ms = ((pcm_samples.len() as f64 / 24_000.0) * 1000.0).round() as u64;
                Ok(TtsCollectedAudio {
                    pcm_samples,
                    wav_data,
                    sample_rate: 24_000,
                    duration_ms,
                }
                .with_text(format!(
                    "Source: {}\nTarget: {}",
                    source_text.join(" "),
                    target_text.join(" ")
                )))
            });

        let current = CANCEL_FLAG.lock().unwrap();
        if cancel.load(Ordering::SeqCst)
            || !current
                .as_ref()
                .is_some_and(|token| Arc::ptr_eq(token, &cancel))
        {
            return;
        }
        match result {
            Ok((audio, text)) => {
                let Some(id) = allocate_clip_id() else { return };
                let clip = CurrentClip {
                    id: id.clone(),
                    text,
                    voice_label: format!("Gemini S2S · {voice}"),
                    created_label: chrono::Local::now().format("%H:%M:%S").to_string(),
                    duration_sec: audio.duration_ms as f32 / 1000.0,
                    sample_rate: audio.sample_rate,
                };
                cache_put(id.clone(), audio.clone());
                cache_method(id.clone(), TtsMethod::GeminiLive);
                let total = audio.pcm_samples.len();
                let sample_rate = audio.sample_rate;
                let recent_limit = recent_limit();
                let status = generated_status(started_at);
                state::with_state(|s| {
                    s.recent.retain(|item| item.id != id);
                    s.recent.insert(
                        0,
                        RecentClip {
                            id: clip.id.clone(),
                            text: clip.text.clone(),
                            voice_label: clip.voice_label.clone(),
                            created_label: clip.created_label.clone(),
                            duration_sec: clip.duration_sec,
                        },
                    );
                    s.recent.truncate(recent_limit);
                    s.current = Some(clip);
                    s.is_generating = false;
                    s.error = None;
                    s.status = status;
                    s.position_sec = 0.0;
                    s.is_playing = true;
                    s.paused = false;
                });
                persist_recent();
                start_pcm_playback(audio.pcm_samples.clone(), sample_rate, total, 0);
            }
            Err(err) => show_generation_error(&err),
        }
        state::sync_to_webview();
    });
}

fn allocate_clip_id() -> Option<String> {
    match next_clip_id() {
        Ok(id) => Some(id),
        Err(error) => {
            // An internal cause: the line says what to do, the log says why.
            crate::log_info!("[TTS Playground] {error}");
            let lang = super::current_ui_language();
            let message = crate::user_failure::UserFailure::from_text(&error)
                .plain_sentence(&lang, Some(crate::api::tts::failure::feature(&lang)));
            state::with_state(|s| {
                s.is_generating = false;
                s.error = Some(message);
                s.status.clear();
            });
            state::sync_to_webview();
            None
        }
    }
}

trait AudioWithText {
    fn with_text(self, text: String) -> (Self, String)
    where
        Self: Sized;
}

impl AudioWithText for TtsCollectedAudio {
    fn with_text(self, text: String) -> (Self, String) {
        (self, text)
    }
}

fn decode_audio_16k_mono(path: &str) -> anyhow::Result<Vec<i16>> {
    let decoder = crate::overlay::screen_record::mf_audio::MfAudioDecoder::new_with_output_format(
        path,
        Some(16_000),
        Some(1),
    )
    .map_err(|error| anyhow::anyhow!("decode source audio: {error}"))?;
    let channels = decoder.channels().max(1) as usize;
    let mut samples = Vec::new();
    while let Some((bytes, _)) = decoder
        .read_samples()
        .map_err(|error| anyhow::anyhow!("decode source audio: {error}"))?
    {
        let floats = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect::<Vec<_>>();
        for frame in floats.chunks(channels) {
            let sample = frame.first().copied().unwrap_or(0.0).clamp(-1.0, 1.0);
            samples.push((sample * i16::MAX as f32) as i16);
        }
    }
    Ok(samples)
}

pub(super) fn cancel_generation() {
    if let Some(cancel) = CANCEL_FLAG.lock().unwrap().as_ref() {
        cancel.store(true, Ordering::SeqCst);
    }
    super::runtime_playback::stop_owned_playback();
    let cancelled = playground_text().tts_playground_cancelled.to_string();
    state::with_state(|s| {
        s.is_generating = false;
        s.is_playing = false;
        s.status = cancelled;
    });
    *PLAYBACK_TIMER.lock().unwrap() = None;
    state::sync_to_webview();
}

pub(super) fn clear_current() -> Result<(), String> {
    super::draft_persistence::set_draft("")?;
    super::draft_persistence::flush().map_err(|error| error.to_string())?;
    state::with_state(|s| s.error = None);
    state::sync_to_webview();
    Ok(())
}
