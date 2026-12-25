//! Processing Block - the fundamental unit of a processing chain.
//!
//! A block represents a single processing step (OCR, translation, TTS, etc.)
//! Multiple blocks can be chained together in a preset.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::model_config::DEFAULT_TEXT_MODEL_ID;

// ============================================================================
// PROCESSING BLOCK
// ============================================================================

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProcessingBlock {
    /// Unique identifier for this block
    #[serde(default = "generate_block_id")]
    pub id: String,

    /// Type of block: "input_adapter", "image", "text", "audio"
    #[serde(default)]
    pub block_type: String,

    /// Model ID to use for processing
    #[serde(default)]
    pub model: String,

    /// Prompt template (supports {language1}, {language2}, etc.)
    #[serde(default)]
    pub prompt: String,

    /// Primary selected language (legacy: maps to language_vars["language1"])
    #[serde(default)]
    pub selected_language: String,

    /// Language variable mappings for prompt template
    #[serde(default)]
    pub language_vars: HashMap<String, String>,

    /// Whether to stream the response
    #[serde(default = "default_true")]
    pub streaming_enabled: bool,

    /// Whether this block explicitly authorizes a provider web-search tool.
    #[serde(default)]
    pub search_enabled: bool,

    /// Render mode: "stream", "plain", "markdown"
    #[serde(default = "default_render_mode")]
    pub render_mode: String,

    /// Whether to show the result overlay
    #[serde(default = "default_true")]
    pub show_overlay: bool,

    /// Auto-copy result to clipboard
    #[serde(default)]
    pub auto_copy: bool,

    /// Auto-speak result using TTS
    #[serde(default)]
    pub auto_speak: bool,
}

fn generate_block_id() -> String {
    format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

fn default_true() -> bool {
    true
}

fn default_render_mode() -> String {
    "markdown_stream".to_string()
}

impl Default for ProcessingBlock {
    fn default() -> Self {
        Self {
            id: generate_block_id(),
            block_type: "text".to_string(),
            model: DEFAULT_TEXT_MODEL_ID.to_string(),
            prompt: "Translate to {language1}. Output ONLY the translation.".to_string(),
            selected_language: "Vietnamese".to_string(),
            language_vars: HashMap::new(),
            streaming_enabled: true,
            search_enabled: false,
            render_mode: "markdown_stream".to_string(),
            show_overlay: true,
            auto_copy: false,
            auto_speak: false,
        }
    }
}
