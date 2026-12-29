use super::file_dialogs;
use super::runtime::{cache_get, local_failure_line, playground_text, sanitize};
use super::runtime_playback::start_pcm_playback;
use super::state::{self, CurrentClip};

pub(super) fn download_wav() -> Result<Option<String>, String> {
    let Some(current) = state::with_state(|s| s.current.clone()) else {
        return Ok(None);
    };
    let Some(audio) = cache_get(&current.id) else {
        return Err(playground_text().tts_playground_clip_not_cached.to_string());
    };
    let default = format!("tts-playground-{}.wav", sanitize(&current.voice_label));
    match file_dialogs::save_wav(&default, &audio.wav_data) {
        Ok(path) => {
            let path_str = path.display().to_string();
            state::with_state(|s| s.status = saved_status(&path_str));
            state::sync_to_webview();
            Ok(Some(path_str))
        }
        Err(err) if err == "Save cancelled" => Ok(None),
        Err(err) => Err(local_failure_line(
            playground_text().tts_playground_save_failed,
            &err,
        )),
    }
}

fn saved_status(path: &str) -> String {
    playground_text()
        .tts_playground_saved_fmt
        .replace("{path}", path)
}

pub(super) fn start_mp3_export() {
    let Some(current) = state::with_state(|s| s.current.clone()) else {
        return;
    };
    let Some(audio) = cache_get(&current.id) else {
        return;
    };
    let default = format!("tts-playground-{}.mp3", sanitize(&current.voice_label));
    state::with_state(|s| {
        s.is_exporting = true;
    });
    state::sync_to_webview();
    crate::bg_thread::spawn(move || {
        match file_dialogs::save_mp3(&default, &audio.wav_data) {
            Ok(path) => state::with_state(|s| {
                s.is_exporting = false;
                s.status = saved_status(&path.display().to_string());
            }),
            Err(err) if err == "Save cancelled" => state::with_state(|s| {
                s.is_exporting = false;
            }),
            Err(err) => {
                let message =
                    local_failure_line(playground_text().tts_playground_save_failed, &err);
                state::with_state(|s| {
                    s.is_exporting = false;
                    s.error = Some(message);
                });
            }
        }
        state::sync_to_webview();
    });
}

// ============================================================================
// Recent clips
// ============================================================================

pub(super) fn play_recent(id: &str) {
    let Some(audio) = cache_get(id) else {
        state::with_state(|s| {
            s.status = playground_text().tts_playground_clip_not_cached.to_string();
        });
        state::sync_to_webview();
        return;
    };
    let recent = state::with_state(|s| s.recent.iter().find(|c| c.id == id).cloned());
    let Some(recent) = recent else { return };
    let current = CurrentClip {
        id: recent.id.clone(),
        text: recent.text.clone(),
        voice_label: recent.voice_label.clone(),
        created_label: recent.created_label.clone(),
        duration_sec: recent.duration_sec,
        sample_rate: audio.sample_rate,
    };
    state::with_state(|s| {
        s.current = Some(current);
        s.is_playing = true;
        s.paused = false;
        s.position_sec = 0.0;
    });
    let total = audio.pcm_samples.len();
    start_pcm_playback(audio.pcm_samples.clone(), audio.sample_rate, total, 0);
    state::sync_to_webview();
}
