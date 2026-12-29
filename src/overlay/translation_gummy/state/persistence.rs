use std::path::{Path, PathBuf};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};

use super::{TranslationGummyTranscriptItem, prune_transcripts};

static WRITE_LOCK: Mutex<()> = Mutex::new(());
static LOAD_FAILED: AtomicBool = AtomicBool::new(false);
static WRITE_FAILED: AtomicBool = AtomicBool::new(false);

pub(super) fn failure(text: &crate::gui::locale::LocaleText) -> Option<String> {
    failure_message(
        &text.translation_gummy,
        LOAD_FAILED.load(Ordering::Acquire),
        WRITE_FAILED.load(Ordering::Acquire),
    )
    .map(String::from)
}

fn failure_message(
    text: &crate::gui::locale::TranslationGummyLocaleText,
    load_failed: bool,
    write_failed: bool,
) -> Option<&'static str> {
    if load_failed {
        Some(text.transcript_load_failed)
    } else if write_failed {
        Some(text.transcript_write_failed)
    } else {
        None
    }
}

#[derive(Serialize, Deserialize)]
struct PersistedTranscript {
    role: String,
    text: String,
    lang: String,
}

fn transcripts_path() -> PathBuf {
    let dir = crate::paths::app_runtime_config_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("translation_gummy_transcripts.json")
}

fn legacy_transcripts_path() -> PathBuf {
    let dir = crate::paths::app_runtime_config_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("bilingual_relay_transcripts.json")
}

fn snapshot(items: &[TranslationGummyTranscriptItem]) -> Vec<PersistedTranscript> {
    items
        .iter()
        .filter(|item| item.is_final)
        .map(|item| PersistedTranscript {
            role: item.role.to_string(),
            text: item.text.clone(),
            lang: item.lang.clone(),
        })
        .collect()
}

fn write_snapshot(path: &Path, items: &[PersistedTranscript]) -> anyhow::Result<()> {
    let _parents = crate::component_registry::lock_ancestors(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("Missing history root"))?,
    )?;
    if path.try_exists()? {
        drop(crate::component_registry::open_regular(path)?);
    }
    crate::atomic_json::write_json_atomic(path, &items)?;
    Ok(())
}

fn save(items: &[PersistedTranscript]) -> bool {
    if LOAD_FAILED.load(Ordering::Acquire) {
        return false;
    }
    let result = write_snapshot(&transcripts_path(), items);
    WRITE_FAILED.store(result.is_err(), Ordering::Release);
    if let Err(error) = result {
        crate::log_info!("Could not save translation history: {error}");
        return false;
    }
    true
}

pub(in crate::overlay::translation_gummy) fn persist_transcripts() {
    let _write = WRITE_LOCK.lock().unwrap();
    let items = {
        let state = super::UI_STATE.lock().unwrap();
        snapshot(&state.transcripts)
    };
    save(&items);
}

pub(super) fn trim_to_saved_limit() {
    // Lazy load already trims in memory. Persist that result even when no
    // rows overflow after load, but don't create a history for an unused tool.
    if !transcripts_path().try_exists().unwrap_or(true)
        && !legacy_transcripts_path().try_exists().unwrap_or(true)
    {
        return;
    }
    edit(|rows| {
        let limit = super::super::current_settings().max_transcript_items;
        prune_transcripts(rows, limit);
    });
}

/// Removals share the writer's order. Publish only after replacement
/// succeeds, so an unsuccessful clear never hides the retained snapshot.
pub(super) fn edit(change: impl FnOnce(&mut Vec<TranslationGummyTranscriptItem>)) {
    let _write = WRITE_LOCK.lock().unwrap();
    let mut state = super::UI_STATE.lock().unwrap();
    let mut rows = state.transcripts.clone();
    change(&mut rows);
    if save(&snapshot(&rows)) {
        state.transcripts = rows;
    }
}

pub(super) fn load_persisted_transcripts(limit: usize) -> Vec<TranslationGummyTranscriptItem> {
    let path = if transcripts_path().try_exists().unwrap_or(true) {
        transcripts_path()
    } else {
        legacy_transcripts_path()
    };
    load_at(&path, limit).unwrap_or_else(|_| {
        LOAD_FAILED.store(true, Ordering::Release);
        crate::log_info!("[Translation history] Existing snapshot unavailable. Preserving it.");
        Vec::new()
    })
}

fn load_at(path: &Path, limit: usize) -> anyhow::Result<Vec<TranslationGummyTranscriptItem>> {
    if !path.try_exists()? {
        return Ok(Vec::new());
    }
    let _parents = crate::component_registry::lock_ancestors(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("Missing history root"))?,
    )?;
    let file = crate::component_registry::open_regular(path)?;
    let items: Vec<PersistedTranscript> = serde_json::from_reader(std::io::BufReader::new(file))?;
    let mut loaded = items
        .into_iter()
        .map(|item| {
            let role: &'static str = match item.role.as_str() {
                "input" => "input",
                "output" => "output",
                "separator" => "separator",
                _ => anyhow::bail!("Unknown transcript role"),
            };
            Ok(TranslationGummyTranscriptItem {
                id: super::super::runtime::next_transcript_id(),
                role,
                text: item.text,
                is_final: true,
                lang: item.lang,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    prune_transcripts(&mut loaded, limit);
    Ok(loaded)
}

#[cfg(test)]
mod tests;
