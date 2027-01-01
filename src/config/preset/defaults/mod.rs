//! Built-in presets, read from `catalog/presets.json`. Android builds its own
//! from the same file, and `catalog/README.md` describes its fields.
//!
//! ```text
//! catalog/presets.json ─┬─► this loader ──────────────► Windows presets, names
//!                       └─► preset_catalog.py ──► Kotlin ► Android presets, names
//! ```

// The fixture needs the host's localized preset names, which the recorder worker lacks.
#[cfg(all(test, not(feature = "recorder-worker")))]
mod parity_tests;
mod refresh;
#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests;

pub(in crate::config) use refresh::{is_released, refresh_prompts};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde::Deserialize;

use super::{Preset, ProcessingBlock};
use crate::config::types::Hotkey;
use crate::model_config::*;

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    #[cfg(not(feature = "recorder-worker"))]
    let raw =
        crate::compressed_assets::text(crate::compressed_assets::TextAsset::BuiltInPresetsCatalog);
    #[cfg(feature = "recorder-worker")]
    let raw = include_str!("../../../../catalog/presets.json");
    serde_json::from_str(raw).expect("catalog/presets.json is valid; a test reads it")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    #[serde(rename = "schema_version")]
    _schema_version: u32,
    languages: Languages,
    prompts: BTreeMap<String, Prompt>,
    presets: Vec<BuiltIn>,
    /// Fingerprints of every prompt that a built-in was ever released with.
    shipped_prompts: BTreeSet<String>,
}

/// The two languages a new installation starts with.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Languages {
    /// What the user reads.
    own: String,
    /// Whom the user writes to.
    foreign: String,
}

/// One line, or several of them to keep a long prompt readable.
#[derive(Deserialize)]
#[serde(untagged)]
enum Prompt {
    Line(String),
    Lines(Vec<String>),
}

impl Prompt {
    fn text(&self) -> String {
        match self {
            Self::Line(line) => line.clone(),
            Self::Lines(lines) => lines.join("\n"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Platform {
    Windows,
    Android,
}

fn all_platforms() -> Vec<Platform> {
    vec![Platform::Windows, Platform::Android]
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Image,
    TextSelect,
    TextInput,
    Mic,
    DeviceAudio,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuiltIn {
    id: String,
    kind: Kind,
    /// By the code of each UI language.
    names: BTreeMap<String, String>,
    /// Where it works; everywhere when left out.
    #[serde(default = "all_platforms")]
    platforms: Vec<Platform>,
    #[serde(default)]
    hotkeys: Vec<Hotkey>,
    /// Opens the wheel to choose a preset and has no steps of its own.
    #[serde(default)]
    master: bool,
    #[serde(default)]
    paste: bool,
    #[serde(default)]
    stop_on_silence: bool,
    #[serde(default)]
    stay_open: bool,
    /// The user types what to do with the input.
    #[serde(default)]
    ask_first: bool,
    #[serde(default)]
    steps: Vec<Step>,
    /// Without any, each step continues with the next one.
    #[serde(default)]
    connections: Vec<(usize, usize)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StepKind {
    Input,
    Image,
    Text,
    Audio,
}

impl StepKind {
    fn block_type(self) -> &'static str {
        match self {
            Self::Input => "input_adapter",
            Self::Image => "image",
            Self::Text => "text",
            Self::Audio => "audio",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    #[serde(rename = "type")]
    kind: StepKind,
    /// The name of a constant of the model catalog, or a model id.
    #[serde(default)]
    model: String,
    /// The name of a shared prompt.
    prompt: Option<String>,
    /// `own`, `foreign`, or the name of a language.
    language: Option<String>,
    render: Option<String>,
    stream: Option<bool>,
    show: Option<bool>,
    #[serde(default)]
    copy: bool,
    #[serde(default)]
    speak: bool,
    #[serde(default)]
    search: bool,
}

/// Finds a constant of the model catalog by its name.
macro_rules! model_constant {
    ($name:expr, $($constant:ident),+ $(,)?) => {
        match $name {
            $(stringify!($constant) => Some($constant),)+
            _ => None,
        }
    };
}

fn model_constant(name: &str) -> Option<&'static str> {
    model_constant!(
        name,
        DEFAULT_IMAGE_MODEL_ID,
        DEFAULT_TEXT_MODEL_ID,
        PRESET_SEARCH_MODEL_ID,
        PRESET_TEXT_GAME_MODEL_ID,
        PRESET_TEXT_ARENA_FAST_MODEL_ID,
        PRESET_TRANSLATE_ARENA_GTX_MODEL_ID,
        PRESET_AUDIO_TRANSCRIBE_MODEL_ID,
        PRESET_AUDIO_CONTINUOUS_MODEL_ID,
        PRESET_AUDIO_DEVICE_CONTINUOUS_MODEL_ID,
        PRESET_AUDIO_DIRECT_TRANSLATE_MODEL_ID,
    )
}

impl Catalog {
    fn language(&self, name: &str) -> String {
        match name {
            "own" => self.languages.own.clone(),
            "foreign" => self.languages.foreign.clone(),
            language => language.to_string(),
        }
    }

    fn prompt(&self, step: &Step) -> String {
        let prompt = step.prompt.as_ref().map(|name| self.prompts[name].text());
        prompt.unwrap_or_default()
    }

    fn block(&self, step: &Step) -> ProcessingBlock {
        let mut block = ProcessingBlock {
            block_type: step.kind.block_type().to_string(),
            model: model_constant(&step.model)
                .unwrap_or(&step.model)
                .to_string(),
            prompt: self.prompt(step),
            streaming_enabled: step.stream.unwrap_or(step.kind == StepKind::Text),
            search_enabled: step.search,
            show_overlay: step.show.unwrap_or(step.kind != StepKind::Input),
            auto_copy: step.copy,
            auto_speak: step.speak,
            ..Default::default()
        };
        if let Some(render) = &step.render {
            block.render_mode.clone_from(render);
        }
        if let Some(language) = &step.language {
            block.selected_language = self.language(language);
            block
                .language_vars
                .insert("language1".to_string(), block.selected_language.clone());
        }
        block
    }

    fn preset(&self, built_in: &BuiltIn) -> Preset {
        let (preset_type, text_input_mode, audio_source) = match built_in.kind {
            Kind::Image => ("image", "select", "mic"),
            Kind::TextSelect => ("text", "select", "mic"),
            Kind::TextInput => ("text", "type", "mic"),
            Kind::Mic => ("audio", "select", "mic"),
            Kind::DeviceAudio => ("audio", "select", "device"),
        };
        Preset {
            id: built_in.id.clone(),
            name: built_in.names["en"].clone(),
            blocks: built_in.steps.iter().map(|step| self.block(step)).collect(),
            block_connections: built_in.connections.clone(),
            prompt_mode: if built_in.ask_first {
                "dynamic".to_string()
            } else {
                "fixed".to_string()
            },
            preset_type: preset_type.to_string(),
            text_input_mode: text_input_mode.to_string(),
            audio_source: audio_source.to_string(),
            auto_paste: built_in.paste,
            auto_stop_recording: built_in.stop_on_silence,
            continuous_input: built_in.stay_open,
            hotkeys: built_in.hotkeys.clone(),
            is_master: built_in.master,
            show_controller_ui: built_in.master,
            ..Default::default()
        }
    }
}

/// All built-in presets in the order the sidebar shows them: image, then text,
/// then audio presets, each group ending with its MASTER.
pub fn get_default_presets() -> Vec<Preset> {
    CATALOG
        .presets
        .iter()
        .filter(|built_in| built_in.platforms.contains(&Platform::Windows))
        .map(|built_in| CATALOG.preset(built_in))
        .collect()
}

/// The name of a built-in preset, in English when the UI language is unknown.
#[cfg(not(feature = "recorder-worker"))]
pub fn preset_name(preset_id: &str, lang_code: &str) -> Option<&'static str> {
    let built_in = CATALOG.presets.iter().find(|it| it.id == preset_id)?;
    let name = built_in.names.get(lang_code);
    Some(name.unwrap_or(&built_in.names["en"]))
}

/// One built-in as a new installation gets it.
#[cfg(all(test, not(feature = "recorder-worker")))]
pub fn default_preset(preset_id: &str) -> Preset {
    get_default_presets()
        .into_iter()
        .find(|preset| preset.id == preset_id)
        .unwrap_or_else(|| panic!("{preset_id} is no built-in preset"))
}
