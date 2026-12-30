//! Preset definition with builder pattern for easy creation.
//!
//! A Preset represents a complete workflow configuration, containing:
//! - A chain of processing blocks
//! - Block connections (for graph-based workflows)
//! - Input/output behavior settings
//! - Hotkey bindings

use serde::{Deserialize, Serialize};

use super::block::ProcessingBlock;
use crate::config::types::Hotkey;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(not(feature = "recorder-worker"), derive(PartialEq))]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// A named chain of processing blocks with its activation settings.
/// Connections refer to positions in the ordered block list.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(not(feature = "recorder-worker"), derive(PartialEq))]
pub struct Preset {
    /// Unique identifier. Built-in presets start with "preset_"
    pub id: String,

    /// Display name
    pub name: String,

    /// Chain of processing blocks
    #[serde(default)]
    pub blocks: Vec<ProcessingBlock>,

    /// Graph connections: (from_block_idx, to_block_idx)
    /// Allows branching: one block can connect to multiple downstream blocks
    #[serde(default)]
    pub block_connections: Vec<(usize, usize)>,

    /// An empty explicit graph has no edges; older presets without this flag
    /// retain the legacy linear interpretation of an empty connection list.
    #[serde(default)]
    pub graph_explicit: bool,

    // -------------------------------------------------------------------------
    // Input Behavior
    // -------------------------------------------------------------------------
    /// Prompt mode: "fixed" or "dynamic" (user types custom prompt)
    #[serde(default = "default_prompt_mode")]
    pub prompt_mode: String,

    /// Type of preset: "image", "text", "audio", "video"
    #[serde(default = "default_preset_type")]
    pub preset_type: String,

    /// Text input mode: "select" (highlight text) or "type" (keyboard input)
    #[serde(default = "default_text_input_mode")]
    pub text_input_mode: String,

    /// Audio source: "mic" or "device"
    #[serde(default = "default_audio_source")]
    pub audio_source: String,

    /// Video capture method
    #[serde(default)]
    pub video_capture_method: String,

    // -------------------------------------------------------------------------
    // Output Behavior
    // -------------------------------------------------------------------------
    /// Auto-paste result to active application
    #[serde(default)]
    pub auto_paste: bool,

    /// Append a newline to copied text.
    #[serde(default = "default_true")]
    pub auto_paste_newline: bool,

    // -------------------------------------------------------------------------
    // Audio Recording Options
    // -------------------------------------------------------------------------
    /// Hide the recording UI overlay
    #[serde(default)]
    pub hide_recording_ui: bool,

    /// Auto-stop recording on silence detection
    #[serde(default)]
    pub auto_stop_recording: bool,

    // -------------------------------------------------------------------------
    // Text Input Options
    // -------------------------------------------------------------------------
    /// Keep input window open after submit (for repeated inputs)
    #[serde(default)]
    pub continuous_input: bool,

    // -------------------------------------------------------------------------
    // Hotkeys
    // -------------------------------------------------------------------------
    /// Keyboard shortcuts to trigger this preset
    #[serde(default)]
    pub hotkeys: Vec<Hotkey>,

    // -------------------------------------------------------------------------
    // Special Flags
    // -------------------------------------------------------------------------
    /// Upcoming/preview feature flag
    #[serde(default)]
    pub is_upcoming: bool,

    /// MASTER preset: shows preset wheel for selection
    #[serde(default)]
    pub is_master: bool,

    /// Controller UI mode: hides advanced UI elements
    #[serde(default)]
    pub show_controller_ui: bool,

    /// Favorite preset for quick access via floating bubble
    #[serde(default)]
    pub is_favorite: bool,

    /// Saved window position and size for this preset
    #[serde(default)]
    pub window_geometry: Option<WindowGeometry>,
}

// ============================================================================
// DEFAULT VALUE FUNCTIONS
// ============================================================================

fn default_prompt_mode() -> String {
    "fixed".to_string()
}

fn default_preset_type() -> String {
    "image".to_string()
}

fn default_text_input_mode() -> String {
    "select".to_string()
}

fn default_audio_source() -> String {
    "mic".to_string()
}

fn default_true() -> bool {
    true
}

// ============================================================================
// PRESET DEFAULT IMPL
// ============================================================================

impl Default for Preset {
    fn default() -> Self {
        Self {
            id: generate_preset_id(),
            name: "New Preset".to_string(),
            blocks: vec![ProcessingBlock::default()],
            block_connections: vec![],
            graph_explicit: false,
            prompt_mode: "fixed".to_string(),
            preset_type: "image".to_string(),
            text_input_mode: "select".to_string(),
            audio_source: "mic".to_string(),
            video_capture_method: "region".to_string(),
            auto_paste: false,
            auto_paste_newline: false,
            hide_recording_ui: false,
            auto_stop_recording: false,
            continuous_input: false,
            hotkeys: vec![],
            is_upcoming: false,
            is_master: false,
            show_controller_ui: false,
            is_favorite: false,
            window_geometry: None,
        }
    }
}

pub(crate) fn generate_preset_id() -> String {
    format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

// ============================================================================
// PRESET HELPER METHODS
// ============================================================================

impl Preset {
    /// First processing node reachable from the execution root, if any.
    #[cfg(not(feature = "recorder-worker"))]
    pub fn first_reachable_processing_index(&self) -> Option<usize> {
        let mut pending = vec![0];
        let mut visited = vec![false; self.blocks.len()];
        while let Some(index) = pending.pop() {
            let Some(block) = self.blocks.get(index) else {
                continue;
            };
            if std::mem::replace(&mut visited[index], true) {
                continue;
            }
            if block.block_type != "input_adapter" {
                return Some(index);
            }
            if self.block_connections.is_empty() && !self.graph_explicit {
                pending.push(index + 1);
            } else {
                pending.extend(
                    self.block_connections
                        .iter()
                        .rev()
                        .filter_map(|&(from, to)| (from == index).then_some(to)),
                );
            }
        }
        None
    }

    /// This preset with what the user typed as the task of its first step.
    #[cfg(not(feature = "recorder-worker"))]
    pub fn with_request(&self, request: &str) -> Self {
        let mut preset = self.clone();
        if let Some(index) = preset.first_reachable_processing_index()
            && let Some(block) = preset.blocks.get_mut(index)
        {
            block.prompt = if block.prompt.is_empty() {
                request.to_string()
            } else {
                format!("{}\n\nUser request: {request}", block.prompt)
            };
        }
        preset
    }

    /// Check if this is a built-in preset (ID starts with "preset_")
    pub fn is_builtin(&self) -> bool {
        self.id.starts_with("preset_")
    }

    /// Replace a preset's configuration while retaining user-owned state that
    /// restore operations must never clear.
    pub fn replace_config_preserving_user_state(&mut self, template: &Self) {
        let hotkeys = std::mem::take(&mut self.hotkeys);
        let is_favorite = self.is_favorite;
        *self = template.clone();
        self.hotkeys = hotkeys;
        self.is_favorite = is_favorite;
    }
}
