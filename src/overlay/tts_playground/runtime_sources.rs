use crate::api::audio::capture_buffer::CaptureBuffer;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::api::tts::types::TtsRequestProfile;
use crate::gui::locale::LocaleText;

use super::file_dialogs;
use super::runtime::{describe_voice, local_failure_line, playground_text, random_preview_text};
use super::state;

pub(super) fn pick_source_audio() -> Result<Option<String>, String> {
    match file_dialogs::pick_audio_file_dialog()? {
        Some(path) => {
            let path_str = path.display().to_string();
            super::runtime_library::select_source(&path).map_err(|error| {
                local_failure_line(
                    playground_text().tts_playground_save_failed,
                    &error.to_string(),
                )
            })?;
            state::sync_to_webview();
            Ok(Some(path_str))
        }
        None => Ok(None),
    }
}

enum MicSession {
    Recording {
        samples: CaptureBuffer,
        stop: Arc<AtomicBool>,
        stream: cpal::Stream,
    },
    Unsaved(Vec<i16>),
}

static MIC_SESSION: Mutex<Option<MicSession>> = Mutex::new(None);

impl MicSession {
    fn finish(self) -> Vec<i16> {
        match self {
            Self::Recording {
                samples,
                stop,
                stream,
            } => {
                stop.store(true, Ordering::Release);
                // Join the producer before taking ownership of the last callback.
                drop(stream);
                samples.take()
            }
            Self::Unsaved(samples) => samples,
        }
    }
}

pub(super) fn stop_at_limit() {
    let reached = matches!(
        MIC_SESSION.lock().unwrap().as_ref(),
        Some(MicSession::Recording { stop, .. }) if stop.load(Ordering::Acquire)
    );
    if reached {
        stop_mic_recording();
    }
}

pub(super) fn start_mic_recording() {
    // A late start event cannot discard an existing recording.
    if matches!(
        MIC_SESSION.lock().unwrap().as_ref(),
        Some(MicSession::Recording { .. })
    ) {
        return;
    }
    if !stop_mic_recording() {
        return;
    }
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop = stop_flag.clone();
    let samples = CaptureBuffer::recording(move || {
        stop.store(true, Ordering::Release);
        super::post_window_message(super::WM_APP_MIC_FINISHED);
    });
    let pause_flag = Arc::new(AtomicBool::new(false));
    let stream = match crate::api::realtime_audio::start_mic_capture(
        samples.clone(),
        stop_flag.clone(),
        pause_flag,
    ) {
        Ok(stream) => stream,
        Err(err) => {
            crate::log_info!("[TTS Playground] microphone unavailable: {err:#}");
            // Any capture start failure leaves the user with no microphone.
            let failure = crate::user_failure::UserFailure {
                kind: crate::user_failure::FailureKind::MicrophoneUnavailable,
                ..crate::user_failure::UserFailure::from_error(&err)
            };
            let message = failure.sentence(&super::current_ui_language(), None);
            state::with_state(|s| {
                s.is_mic_recording = false;
                s.error = Some(message);
                s.status.clear();
            });
            state::sync_to_webview();
            return;
        }
    };
    *MIC_SESSION.lock().unwrap() = Some(MicSession::Recording {
        samples,
        stop: stop_flag,
        stream,
    });
    state::with_state(|s| {
        s.is_mic_recording = true;
        s.error = None;
        s.status = playground_text().tts_playground_mic_recording.replace(
            "{minutes}",
            &(crate::api::audio::retention::MAX_RECORDING_SECONDS / 60).to_string(),
        );
    });
    state::sync_to_webview();
}

fn save_recording(
    slot: &Mutex<Option<MicSession>>,
    save: impl FnOnce(&[i16]) -> anyhow::Result<()>,
) -> anyhow::Result<Option<usize>> {
    let Some(session) = slot.lock().unwrap().take() else {
        return Ok(None);
    };
    let samples = session.finish();
    if !samples.is_empty()
        && let Err(error) = save(&samples)
    {
        *slot.lock().unwrap() = Some(MicSession::Unsaved(samples));
        return Err(error);
    }
    Ok(Some(samples.len()))
}

pub(super) fn stop_mic_recording() -> bool {
    let outcome = save_recording(&MIC_SESSION, super::runtime_library::save_microphone);
    let (error, status, saved) = match outcome {
        Ok(None) => return true,
        Ok(Some(0)) => (
            Some(
                playground_text()
                    .tts_playground_no_audio_captured
                    .to_owned(),
            ),
            String::new(),
            true,
        ),
        Ok(Some(len)) => (
            None,
            playground_text()
                .tts_playground_mic_saved_fmt
                .replace("{seconds}", &format!("{:.1}", len as f32 / 16_000.0)),
            true,
        ),
        Err(error) => (
            Some(local_failure_line(
                playground_text().tts_playground_mic_save_failed,
                &format!("{error:#}"),
            )),
            String::new(),
            false,
        ),
    };
    state::with_state(|s| {
        s.is_mic_recording = false;
        s.error = error;
        s.status = status;
    });
    state::sync_to_webview();
    saved
}

pub(super) fn preview_voice(speaker_name: &str) {
    let (profile, text, speaker) = match crate::APP.lock() {
        Ok(app) => {
            let lang = app.config.ui_language.clone();
            let locale = LocaleText::get(&lang);
            let speaker = if speaker_name.trim().is_empty() {
                describe_voice(app.config.tts_playground.method.clone())
            } else {
                speaker_name.to_string()
            };
            (
                TtsRequestProfile::from(&app.config.tts_playground),
                random_preview_text(&locale, &speaker),
                speaker,
            )
        }
        Err(_) => return,
    };
    super::runtime_playback::preview_profile(&text, profile);
    state::with_state(|s| {
        s.status = previewing_status(&speaker);
        s.error = None;
    });
    state::sync_to_webview();
}

fn previewing_status(voice: &str) -> String {
    playground_text()
        .tts_playground_previewing_fmt
        .replace("{voice}", voice)
}

pub(super) fn reset_provider(provider: &str) {
    if let Ok(mut app) = crate::APP.lock() {
        if provider == "edge" {
            app.config.tts_playground.edge_settings = Default::default();
        }
        crate::config::save_config(&app.config);
    }
    state::sync_to_webview();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_recording_is_retained_until_a_successful_retry() {
        let slot = Mutex::new(Some(MicSession::Unsaved(vec![1, 2, 3])));
        let failed = save_recording(&slot, |samples| {
            assert_eq!(samples, [1, 2, 3]);
            assert!(slot.try_lock().is_ok());
            anyhow::bail!("write interrupted")
        });
        assert!(failed.is_err());
        let len = save_recording(&slot, |samples| {
            assert_eq!(samples, [1, 2, 3]);
            Ok(())
        })
        .unwrap();
        assert_eq!(len, Some(3));
        assert_eq!(save_recording(&slot, |_| unreachable!()).unwrap(), None);
    }
}
