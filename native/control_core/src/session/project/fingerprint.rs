//! Privacy-safe deterministic fingerprints for structured tool requests.
//!
//! Used to tell whether a terminal `state=done` tool call genuinely matches
//! an already-succeeded step without logging or storing raw arguments.

use serde_json::Value;

use crate::types::{PlaybackAction, Work};

const FNV1A_128_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV1A_128_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

struct Hasher(u128);

impl Hasher {
    fn new() -> Self {
        Self(FNV1A_128_OFFSET)
    }

    fn byte(&mut self, value: u8) {
        self.0 ^= u128::from(value);
        self.0 = self.0.wrapping_mul(FNV1A_128_PRIME);
    }

    fn bytes(&mut self, data: &[u8]) {
        for &b in data {
            self.byte(b);
        }
    }

    fn len_prefixed_str(&mut self, value: &str) {
        self.bytes(&(value.len() as u64).to_le_bytes());
        self.bytes(value.as_bytes());
    }

    fn json(&mut self, value: &Value) {
        match value {
            Value::Null => self.byte(0x00),
            Value::Bool(flag) => {
                self.byte(0x01);
                self.byte(u8::from(*flag));
            }
            Value::Number(num) => {
                if let Some(int) = num.as_i64() {
                    self.byte(0x02);
                    self.bytes(&int.to_le_bytes());
                } else if let Some(uint) = num.as_u64() {
                    self.byte(0x03);
                    self.bytes(&uint.to_le_bytes());
                } else if let Some(float) = num.as_f64() {
                    let normalized = if float == 0.0 { 0.0 } else { float };
                    self.byte(0x04);
                    self.bytes(&normalized.to_bits().to_le_bytes());
                } else {
                    self.byte(0x05);
                    self.len_prefixed_str(&num.to_string());
                }
            }
            Value::String(text) => {
                self.byte(0x06);
                self.len_prefixed_str(text);
            }
            Value::Array(items) => {
                self.byte(0x07);
                self.bytes(&(items.len() as u64).to_le_bytes());
                for item in items {
                    self.json(item);
                }
            }
            Value::Object(map) => {
                let mut entries: Vec<(&str, &Value)> = map
                    .iter()
                    .filter(|(_, val)| !val.is_null())
                    .map(|(key, val)| (key.as_str(), val))
                    .collect();
                entries.sort_unstable_by_key(|(key, _)| *key);
                self.byte(0x08);
                self.bytes(&(entries.len() as u64).to_le_bytes());
                for (key, val) in entries {
                    self.len_prefixed_str(key);
                    self.json(val);
                }
            }
        }
    }

    fn finish(self) -> u128 {
        self.0
    }
}

/// State domain that a [`Work`] item can mutate.
///
/// Used to invalidate earlier completed fingerprints when a later operation
/// may have overwritten or altered the same state domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MutationScope {
    ReadOnly,
    Clipboard,
    Volume,
    Playback,
    Theme,
    File(u128),
    FileAny,
    Browser,
    Ui,
    Broad,
}

impl MutationScope {
    /// Whether an earlier entry in `self` can no longer be assumed current
    /// after a later entry in `later` was recorded.
    pub(crate) fn invalidated_by(self, later: Self) -> bool {
        match (self, later) {
            (_, Self::ReadOnly) => false,
            (Self::Broad, _) | (_, Self::Broad) | (Self::ReadOnly, _) => true,
            (Self::File(_), Self::FileAny) | (Self::FileAny, Self::File(_)) => true,
            (a, b) => a == b,
        }
    }
}

pub(crate) fn scope_of_work(work: &Work) -> MutationScope {
    match work {
        Work::Look(_) | Work::Read(_) => MutationScope::ReadOnly,
        Work::Playback(req) => match req.action {
            PlaybackAction::Status => MutationScope::ReadOnly,
            PlaybackAction::Pause
            | PlaybackAction::Play
            | PlaybackAction::Toggle
            | PlaybackAction::Next
            | PlaybackAction::Previous
            | PlaybackAction::Stop => MutationScope::Playback,
            PlaybackAction::VolumeUp
            | PlaybackAction::VolumeDown
            | PlaybackAction::Mute
            | PlaybackAction::SetVolume(_) => MutationScope::Volume,
        },
        Work::OpenUrl(_) => MutationScope::Browser,
        Work::Steps(_) | Work::Batch(_) | Work::Program(_) | Work::Native(_) => {
            MutationScope::Broad
        }
        Work::System(req) => scope_of_system(&req.action, &req.args),
    }
}

fn scope_of_system(action: &str, args: &Value) -> MutationScope {
    match action.trim().to_ascii_lowercase().as_str() {
        "capabilities"
        | "storage"
        | "audio"
        | "audio_devices"
        | "process"
        | "processes"
        | "clipboard"
        | "list_files"
        | "read_artifact"
        | "browser_wait_for"
        | "list_apps"
        | "volume_get"
        | "volume_status"
        | "theme_status"
        | "query_cursor_and_screen"
        | "query_system_info"
        | "query_disk_space"
        | "query_battery"
        | "query_top_processes"
        | "query_network"
        | "query_datetime"
        | "datetime" => MutationScope::ReadOnly,
        "clipboard_set" => MutationScope::Clipboard,
        "volume_set" | "volume_up" | "volume_down" | "volume_mute" | "volume_unmute"
        | "volume_toggle_mute" | "mute" | "unmute" => MutationScope::Volume,
        "media_next" | "media_previous" => MutationScope::Playback,
        "dark_mode_on" | "dark_mode_off" => MutationScope::Theme,
        "exact_edit" | "save_artifact" => args
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or(MutationScope::FileAny, |path| {
                MutationScope::File(normalized_path_hash(path))
            }),
        "browser_history" | "browser_dialog" | "browser_upload" => MutationScope::Browser,
        "browser_eval" => MutationScope::Broad,
        "launch_app"
        | "settings"
        | "maximize_window"
        | "minimize_window"
        | "restore_window"
        | "snap_window_left"
        | "snap_window_right"
        | "show_desktop"
        | "task_view"
        | "next_virtual_desktop"
        | "prev_virtual_desktop"
        | "new_virtual_desktop"
        | "close_virtual_desktop"
        | "open_settings"
        | "open_display_settings"
        | "open_sound_settings"
        | "open_wifi_settings"
        | "open_bluetooth_settings"
        | "open_storage_settings"
        | "open_power_settings"
        | "open_apps_settings"
        | "open_windows_update"
        | "open_night_light"
        | "open_task_manager"
        | "open_snipping_tool"
        | "open_clipboard_history"
        | "open_quick_settings"
        | "open_notifications"
        | "open_file_explorer"
        | "lock_workstation" => MutationScope::Ui,
        // Unknown future actions default to Broad so they never allow stale
        // duplicate suppression across conflicting operations.
        _ => MutationScope::Broad,
    }
}

fn normalized_path_hash(path: &str) -> u128 {
    let mut normalized = path.replace('\\', "/").to_ascii_lowercase();
    while normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }
    let mut hasher = Hasher::new();
    hasher.byte(b'F');
    hasher.len_prefixed_str(&normalized);
    hasher.finish()
}

pub(crate) fn of_work(tool: &str, work: &Work) -> u128 {
    let mut hasher = Hasher::new();
    hasher.len_prefixed_str(tool);
    match work {
        Work::System(req) => {
            hasher.byte(b'S');
            hasher.len_prefixed_str(&req.action.trim().to_ascii_lowercase());
            hasher.json(&req.args);
        }
        Work::OpenUrl(url) => {
            hasher.byte(b'U');
            hasher.len_prefixed_str(url.trim());
        }
        Work::Look(req) => {
            hasher.byte(b'L');
            if let Ok(value) = serde_json::to_value(req) {
                hasher.json(&value);
            }
        }
        Work::Read(req) => {
            hasher.byte(b'R');
            if let Ok(value) = serde_json::to_value(req) {
                hasher.json(&value);
            }
        }
        Work::Playback(req) => {
            hasher.byte(b'P');
            if let Ok(value) = serde_json::to_value(req) {
                hasher.json(&value);
            }
        }
        Work::Program(req) => {
            hasher.byte(b'C');
            if let Ok(value) = serde_json::to_value(req) {
                hasher.json(&value);
            }
        }
        Work::Native(calls) => {
            hasher.byte(b'N');
            if let Ok(value) = serde_json::to_value(calls) {
                hasher.json(&value);
            }
        }
        Work::Steps(plan) => {
            hasher.byte(b'D');
            hasher.len_prefixed_str(&format!("{plan:?}"));
        }
        Work::Batch(batch) => {
            hasher.byte(b'B');
            hasher.len_prefixed_str(&format!("{batch:?}"));
        }
    }
    hasher.finish()
}
