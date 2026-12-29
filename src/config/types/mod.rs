//! Configuration types module.
//!
//! This module organizes configuration-related types into logical groups:
//! - `translation_gummy`: Settings for the Translation Gummy mini app
//! - `enums`: Core enums (ThemeMode)
//! - `hotkey`: Hotkey binding type
//! - `model_priority`: Smart retry priority chains
//! - `tts`: TTS-related types (TtsMethod, EdgeTtsSettings, etc.)

mod custom_models;
mod enums;
mod hotkey;
mod live_translate;
mod model_priority;
mod preset_model_update;
mod profile;
mod restore_defaults;
mod result_overlay;
mod screen_translate;
mod translation_gummy;
mod tts;

// Re-export all types for easy access
pub use live_translate::LiveTranslateSettings;
#[cfg(not(feature = "recorder-worker"))]
pub use screen_translate::ScreenTranslateRegion;
pub use screen_translate::ScreenTranslateSettings;
pub use translation_gummy::TranslationGummySettings;
#[cfg(not(feature = "recorder-worker"))]
pub use translation_gummy::{MAX_TRANSCRIPT_ITEMS, MIN_TRANSCRIPT_ITEMS};

pub const RECENT_CLIP_RANGE: std::ops::RangeInclusive<usize> = 5..=50;
pub const RECORDER_PROJECT_RANGE: std::ops::RangeInclusive<usize> = 10..=100;
pub const RECORDER_UPLOAD_RANGE: std::ops::RangeInclusive<usize> = 4..=24;

pub use custom_models::{CustomModelDefinition, CustomModelType};

pub use enums::{
    DEFAULT_HISTORY_LIMIT, DEFAULT_PROJECTS_LIMIT, MAX_HISTORY_LIMIT, MIN_HISTORY_LIMIT, ThemeMode,
    get_system_ui_language,
};

pub use hotkey::Hotkey;

pub use model_priority::{AdaptiveModelPriority, LiveModelOverrides, ModelPriorityChains};

pub(crate) use preset_model_update::PresetModelDefaults;
pub use preset_model_update::{
    PendingPresetModelUpdate, RecommendationBaseline, RecommendedProviderDefaults,
};

pub use profile::PresetProfile;

pub use restore_defaults::RestoreDefaultsSelection;

pub use result_overlay::default_result_overlay_opacity_percent;
#[cfg(not(feature = "recorder-worker"))]
pub use result_overlay::{
    MAX_RESULT_OVERLAY_OPACITY_PERCENT, MIN_RESULT_OVERLAY_OPACITY_PERCENT,
    normalize_result_overlay_opacity_percent,
};

#[cfg(not(feature = "recorder-worker"))]
pub use tts::TtsPlaygroundMode;
pub use tts::{
    EdgeTtsSettings, EdgeTtsVoiceConfig, TtsLanguageCondition, TtsMethod, TtsPlaygroundSettings,
    default_tts_language_conditions,
};
