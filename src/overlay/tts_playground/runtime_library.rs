//! Serialize generation and edits against the on-disk list. Only the current
//! audio is kept decoded; reopening a large library reads its metadata alone.

use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::library::Library;
use super::runtime::{PLAYBACK_TIMER, local_failure_line};
use super::runtime_playback::{start_pcm_playback, stop_owned_playback};
use super::state::{self, CurrentClip};
use crate::api::tts::types::{SOURCE_SAMPLE_RATE, TtsCollectedAudio};
use crate::config::TtsMethod;

#[derive(Default)]
struct Session {
    decoded: Option<(String, Arc<TtsCollectedAudio>)>,
}

static SESSION: Mutex<Session> = Mutex::new(Session { decoded: None });

fn settings() -> Result<(usize, PathBuf)> {
    let app = crate::APP
        .lock()
        .map_err(|_| anyhow!("Settings unavailable"))?;
    let config = &app.config.tts_playground;
    Ok((
        app.retention_limits.clips,
        PathBuf::from(&config.source_audio.source_audio_path),
    ))
}

fn commit_settings(change: impl FnOnce(&mut crate::config::Config)) -> Result<()> {
    let mut app = crate::APP
        .lock()
        .map_err(|_| anyhow!("Settings unavailable"))?;
    let mut updated = app.config.clone();
    change(&mut updated);
    crate::config::try_save_config(&updated)?;
    app.config = updated;
    Ok(())
}

fn save_source(path: &Path) -> Result<()> {
    commit_settings(|config| {
        config.tts_playground.source_audio.source_audio_path = path.to_string_lossy().into_owned();
    })
}

pub(super) fn select_source(path: &Path) -> Result<()> {
    let _session = SESSION.lock().unwrap();
    save_source(path)?;
    if let Ok(mut library) = Library::open() {
        library.reconcile(path);
    }
    Ok(())
}

pub(super) fn save_microphone(samples: &[i16]) -> Result<()> {
    let _session = SESSION.lock().unwrap();
    let mut library = Library::open()?;
    library.microphone(samples, save_source)?;
    library.reconcile(&settings()?.1);
    Ok(())
}

fn storage_error(error: &anyhow::Error) -> String {
    let text = crate::gui::locale::LocaleText::get(&super::current_ui_language());
    local_failure_line(text.storage().clips_failed, &error.to_string())
}

pub(super) fn cache_get(id: &str) -> Option<Arc<TtsCollectedAudio>> {
    let mut session = SESSION.lock().unwrap();
    if let Some((key, audio)) = &session.decoded
        && key == id
    {
        return Some(audio.clone());
    }
    match Library::open().and_then(|library| library.audio(id)) {
        Ok(audio) => {
            let audio = Arc::new(audio);
            session.decoded = Some((id.to_owned(), audio.clone()));
            Some(audio)
        }
        Err(error) => {
            let message = storage_error(&error);
            state::with_state(|s| s.error = Some(message));
            state::sync_to_webview();
            None
        }
    }
}

pub(super) fn record_generated(
    clip: CurrentClip,
    method: TtsMethod,
    audio: TtsCollectedAudio,
    status: String,
) {
    let mut session = SESSION.lock().unwrap();
    let audio = Arc::new(audio);
    let saved = (|| -> Result<_> {
        anyhow::ensure!(
            crate::config::unread_config_path().is_none(),
            "Settings unavailable"
        );
        let (limit, source) = settings()?;
        let mut library = Library::open()?;
        library.add(&clip, method, &audio, limit)?;
        if crate::config::unread_config_path().is_none() {
            library.reconcile(&source);
        }
        Ok(library.snapshot())
    })();
    // A failed disk write must still let the user hear and export the result.
    session.decoded = Some((clip.id.clone(), audio.clone()));
    let error = saved.as_ref().err().map(storage_error);
    state::with_state(|s| {
        if let Ok(rows) = saved {
            s.recent = rows;
        }
        s.current = Some(clip);
        s.is_generating = false;
        s.error = error;
        s.status = status;
        s.position_sec = 0.0;
        s.is_playing = true;
        s.paused = false;
    });
    start_pcm_playback(
        audio.pcm_samples.clone(),
        audio.sample_rate,
        audio.pcm_samples.len(),
        0,
    );
}

enum Edit<'a> {
    Open,
    Refresh,
    Delete(&'a str),
    Clear,
}

fn edit(change: Edit<'_>) -> Result<()> {
    let mut session = SESSION.lock().unwrap();
    let loaded = state::with_state(|s| s.current.is_some() || !s.recent.is_empty());
    if matches!(change, Edit::Open) && loaded {
        return Ok(());
    }
    if matches!(change, Edit::Refresh) && !Library::directory().try_exists()? {
        return Ok(());
    }
    let mut library = Library::open()?;
    let (mut limit, source) = settings()?;
    let readable = crate::config::unread_config_path().is_none();
    if !readable {
        limit = *crate::config::types::RECENT_CLIP_RANGE.end();
    }
    library.retain(
        |id| match change {
            Edit::Clear => false,
            Edit::Delete(removed) => id != removed,
            _ => true,
        },
        limit,
    )?;
    if readable {
        library.reconcile(&source);
    }
    let recent = library.snapshot();
    let stopped = state::with_state(|s| {
        let removed = s.current.as_ref().is_some_and(|current| {
            (matches!(change, Edit::Clear) || s.recent.iter().any(|old| old.id == current.id))
                && !recent.iter().any(|clip| clip.id == current.id)
        });
        if removed {
            s.current = None;
            s.is_playing = false;
            s.paused = false;
            s.position_sec = 0.0;
        } else if !loaded && matches!(change, Edit::Open | Edit::Refresh) {
            s.current = recent.first().map(|clip| CurrentClip {
                id: clip.id.clone(),
                text: clip.text.clone(),
                voice_label: clip.voice_label.clone(),
                created_label: clip.created_label.clone(),
                duration_sec: clip.duration_sec,
                sample_rate: SOURCE_SAMPLE_RATE,
            });
        }
        s.recent = recent;
        s.error = None;
        removed
    });
    if stopped {
        session.decoded = None;
        stop_owned_playback();
        *PLAYBACK_TIMER.lock().unwrap() = None;
    }
    Ok(())
}

fn apply(change: Edit<'_>) {
    if let Err(error) = edit(change) {
        let message = storage_error(&error);
        state::with_state(|s| s.error = Some(message));
    }
    state::sync_to_webview();
}

pub(super) fn hydrate_recent_once() {
    if let Err(error) = edit(Edit::Open) {
        let message = storage_error(&error);
        state::with_state(|s| s.error = Some(message));
    }
}

pub(crate) fn request_prune() {
    use crate::task_runtime::{TaskClass, spawn_detached};
    spawn_detached(TaskClass::Maintenance, "clip-retention", || {
        // The session lock orders this with generation and manual deletion.
        // Re-read the saved limit there in case a newer drag already completed.
        if let Err(error) = edit(Edit::Refresh) {
            let message = storage_error(&error);
            state::with_state(|s| s.error = Some(message));
        }
        crate::gui::settings_ui::global::retention_finished();
        super::update_settings();
    });
}

pub(super) fn delete_recent(id: &str) {
    apply(Edit::Delete(id));
}

pub(super) fn clear_recent() {
    apply(Edit::Clear);
}
