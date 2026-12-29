//! Persistent input history for text inputs
//! Supports arrow up/down navigation through previous inputs

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

static STORAGE_FAILED: AtomicBool = AtomicBool::new(false);

pub fn persistence_failed() -> bool {
    STORAGE_FAILED.load(Ordering::Acquire)
}

const MAX_HISTORY_SIZE: usize = 200;
const MAX_STORED_ENTRY_CHARS: usize = 65_536;

/// Global input history manager
pub static INPUT_HISTORY: LazyLock<Mutex<InputHistory>> =
    LazyLock::new(|| Mutex::new(InputHistory::load()));

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InputHistory {
    /// List of previous inputs (oldest first, newest last)
    entries: Vec<String>,

    /// Navigation position; `None` when not navigating. `entries.len()` is the
    /// draft slot. Never persisted, so a loaded history starts with no position.
    #[serde(skip)]
    cursor: Option<usize>,

    /// Temporary storage for current input when navigating
    #[serde(skip)]
    current_draft: String,
    #[serde(skip)]
    read_failed: bool,
}

impl InputHistory {
    /// Get the path to the history file
    fn history_path() -> PathBuf {
        let config_dir = crate::paths::app_runtime_config_dir();
        let _ = fs::create_dir_all(&config_dir);
        config_dir.join("input_history.json")
    }

    /// Load history from disk
    pub fn load() -> Self {
        let history = Self::load_at(&Self::history_path());
        STORAGE_FAILED.store(history.read_failed, Ordering::Release);
        history
    }

    fn load_at(path: &std::path::Path) -> Self {
        let read = || -> std::io::Result<Self> {
            match fs::symlink_metadata(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(Self::default());
                }
                Ok(metadata)
                    if metadata.is_file()
                        && !crate::component_registry::is_reparse_point(&metadata)
                        && metadata.len() <= 80 * 1024 * 1024 => {}
                _ => return Err(std::io::ErrorKind::InvalidData.into()),
            }
            let mut history: Self = serde_json::from_slice(&fs::read(path)?)?;
            history.prune(MAX_HISTORY_SIZE);
            Ok(history)
        };
        read().unwrap_or_else(|_| Self {
            read_failed: true,
            ..Self::default()
        })
    }

    /// Save history to disk
    fn save(&self) -> bool {
        let saved = self.save_at(&Self::history_path());
        STORAGE_FAILED.store(!saved, Ordering::Release);
        saved
    }

    fn save_at(&self, path: &std::path::Path) -> bool {
        !self.read_failed && crate::atomic_json::write_json_atomic(path, self).is_ok()
    }

    /// Add a new entry to history (called on submit)
    pub fn add_entry(&mut self, text: &str, max_items: usize) {
        let text = normalized_entry(text);
        if text.is_empty() {
            return;
        }

        // Remove duplicate if exists (so we can move it to the end)
        self.entries.retain(|e| e != &text);

        // Add to end (Newest)
        self.entries.push(text);

        // Limit size (remove from front/Oldest)
        self.prune(max_items);

        // Reset navigation state
        self.reset_navigation();

        // Persist
        self.save();
    }

    /// Start navigation (called when arrow key pressed on empty navigation state)
    /// Returns the text to show, or None if no history
    pub fn navigate_up(&mut self, current_text: &str) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }

        // If not currently navigating, save the draft and start past the newest entry.
        let index = match self.cursor {
            Some(index) => index.min(self.entries.len()),
            None => {
                self.current_draft = current_text.to_string();
                self.entries.len()
            }
        };

        // Move up (towards older entries / index 0)
        let index = index.saturating_sub(1);
        self.cursor = Some(index);
        self.entries.get(index).cloned()
    }

    /// Navigate down (towards newer entries or back to draft)
    /// Returns the text to show
    pub fn navigate_down(&mut self, _current_text: &str) -> Option<String> {
        let index = self.cursor?.saturating_add(1);
        if index >= self.entries.len() {
            // Returned to draft
            let draft = self.current_draft.clone();
            self.reset_navigation();
            Some(draft)
        } else {
            self.cursor = Some(index);
            self.entries.get(index).cloned()
        }
    }

    /// Reset navigation state (called when input is hidden or submitted)
    pub fn reset_navigation(&mut self) {
        self.cursor = None;
        self.current_draft.clear();
    }

    fn prune(&mut self, max_items: usize) {
        let max_items = max_items.clamp(10, MAX_HISTORY_SIZE);
        let overflow = self.entries.len().saturating_sub(max_items);
        if overflow > 0 {
            self.entries.drain(..overflow);
            self.reset_navigation();
        }
    }

    fn clear(&mut self) -> bool {
        let empty = Self {
            read_failed: self.read_failed,
            ..Self::default()
        };
        if !empty.save() {
            return false;
        }
        *self = empty;
        true
    }
}

fn normalized_entry(text: &str) -> String {
    text.trim().chars().take(MAX_STORED_ENTRY_CHARS).collect()
}

fn configured_limit() -> usize {
    crate::APP
        .lock()
        .map(|app| app.retention_limits.library)
        .unwrap_or(MAX_HISTORY_SIZE)
}

/// Convenience function to add entry to global history
pub fn add_to_history(text: &str) {
    let limit = configured_limit();
    if let Ok(mut history) = INPUT_HISTORY.lock() {
        history.add_entry(text, limit);
    }
}

/// Navigate up in history, returns text to show or None
pub fn navigate_history_up(current_text: &str) -> Option<String> {
    let limit = configured_limit();
    if let Ok(mut history) = INPUT_HISTORY.lock() {
        history.prune(limit);
        history.navigate_up(current_text)
    } else {
        None
    }
}

/// Navigate down in history, returns text to show or None
pub fn navigate_history_down(current_text: &str) -> Option<String> {
    if let Ok(mut history) = INPUT_HISTORY.lock() {
        history.navigate_down(current_text)
    } else {
        None
    }
}

pub fn request_prune(limit: usize) {
    if let Ok(mut history) = INPUT_HISTORY.lock() {
        let mut trimmed = history.clone();
        trimmed.prune(limit);
        if trimmed.entries.len() != history.entries.len() && trimmed.save() {
            *history = trimmed;
        }
    }
}

pub fn clear_all() -> bool {
    INPUT_HISTORY
        .lock()
        .is_ok_and(|mut history| history.clear())
}

/// Reset history navigation
pub fn reset_history_navigation() {
    if let Ok(mut history) = INPUT_HISTORY.lock() {
        history.reset_navigation();
    }
}

#[cfg(test)]
mod tests {
    use super::{InputHistory, MAX_STORED_ENTRY_CHARS, normalized_entry};

    #[test]
    fn unreadable_input_history_cannot_be_replaced_by_a_trimmed_empty_list() {
        let temp = crate::paths::TestTempDir::new("input-history");
        let path = temp.join("input_history.json");
        std::fs::write(&path, b"{malformed").unwrap();
        let mut history = InputHistory::load_at(&path);
        history.prune(10);
        assert!(!history.save_at(&path));
        assert_eq!(std::fs::read(path).unwrap(), b"{malformed");
    }

    #[test]
    fn input_history_uses_the_shared_limit_and_bounds_each_entry() {
        let mut history = InputHistory {
            entries: (0..15).map(|index| format!("entry-{index}")).collect(),
            ..InputHistory::default()
        };
        history.prune(10);
        assert_eq!(history.entries.len(), 10);
        assert_eq!(history.entries.first().map(String::as_str), Some("entry-5"));

        assert_eq!(
            normalized_entry(&"x".repeat(MAX_STORED_ENTRY_CHARS + 10))
                .chars()
                .count(),
            MAX_STORED_ENTRY_CHARS
        );
    }

    #[test]
    fn loaded_history_starts_at_the_newest_entry_and_keeps_the_draft() {
        let mut history: InputHistory =
            serde_json::from_str(r#"{"entries":["oldest","middle","newest"]}"#).unwrap();
        assert_eq!(history.navigate_up("draft").as_deref(), Some("newest"));
        assert_eq!(history.navigate_up("ignored").as_deref(), Some("middle"));
        assert_eq!(history.navigate_up("ignored").as_deref(), Some("oldest"));
        assert_eq!(history.navigate_up("ignored").as_deref(), Some("oldest"));
        assert_eq!(history.navigate_down("").as_deref(), Some("middle"));
        assert_eq!(history.navigate_down("").as_deref(), Some("newest"));
        assert_eq!(history.navigate_down("").as_deref(), Some("draft"));
        assert_eq!(history.navigate_down(""), None);
    }
}
