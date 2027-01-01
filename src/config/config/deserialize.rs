//! Size-conscious decoding for the flat, stable config file schema.
//!
//! Serde's derived visitor for this wide struct emitted one very large dispatch
//! function. Decode through a JSON object instead: defaults keep old files
//! forward-compatible, unknown future fields remain harmless, and malformed
//! values still fail the whole load so the caller can preserve the file.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::Config;

/// Former key names still found in config files, as `(old, current)`. A file
/// holding only the old key loads it as the current field; when both exist
/// the current key wins. The next save writes only the current name.
const RENAMED_FIELDS: &[(&str, &str)] = &[
    // Translation Gummy settings written by v5.0.0.
    ("bilingual_relay", "translation_gummy"),
];

fn adopt_renamed_fields(object: &mut Map<String, Value>) {
    for (old, current) in RENAMED_FIELDS {
        if let Some(value) = object.remove(*old)
            && !object.contains_key(*current)
        {
            object.insert((*current).to_owned(), value);
        }
    }
}

fn replace_field<T: DeserializeOwned>(
    object: &mut Map<String, Value>,
    name: &str,
    target: &mut T,
) -> Result<(), String> {
    let Some(value) = object.remove(name) else {
        return Ok(());
    };
    *target = serde_json::from_value(value)
        .map_err(|error| format!("invalid config field `{name}`: {error}"))?;
    Ok(())
}

impl<'de> Deserialize<'de> for Config {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let object = Map::<String, Value>::deserialize(deserializer)?;
        decode_config_map(object).map_err(serde::de::Error::custom)
    }
}

#[inline(never)]
fn decode_config_map(mut object: Map<String, Value>) -> Result<Config, String> {
    adopt_renamed_fields(&mut object);
    let mut config = Config::default();

    macro_rules! field {
        ($name:ident) => {
            replace_field(&mut object, stringify!($name), &mut config.$name)?;
        };
    }

    field!(api_key);
    field!(gemini_api_key);
    field!(openrouter_api_key);
    field!(nvidia_api_key);
    field!(presets);
    field!(active_preset_idx);
    field!(preset_profiles);
    field!(active_preset_profile_idx);
    field!(offered_builtin_preset_ids);
    field!(appended_presets_placed);
    field!(theme_mode);
    field!(ui_language);
    field!(max_history_items);
    #[cfg(not(feature = "recorder-worker"))]
    {
        // In older files this single preference governed both collections.
        config.max_creation_items = config.max_history_items;
        field!(max_creation_items);
    }
    field!(max_screen_record_projects);
    field!(auto_delete_recorded_projects);
    field!(max_screen_record_recent_uploads);
    field!(favorite_overlay_opacity);
    field!(result_controls_discovery_pulse_count);
    field!(restore_defaults_selection);
    field!(pending_preset_model_update);
    if object.contains_key("recommendation_baseline") {
        field!(recommendation_baseline);
    } else {
        config.recommendation_baseline = None;
    }
    field!(start_in_tray);
    field!(show_startup_animation);
    field!(run_as_admin_on_startup);
    field!(run_at_startup);
    field!(authorized_startup_path);
    field!(use_groq);
    field!(use_gemini);
    field!(use_openrouter);
    field!(use_nvidia);
    field!(use_ollama);
    field!(model_priority_chains);
    field!(adaptive_model_priority);
    field!(ollama_base_url);
    field!(ollama_vision_model);
    field!(ollama_text_model);
    field!(custom_models);
    field!(realtime_translation_model);
    field!(realtime_transcription_model);
    field!(realtime_custom_vocabulary);
    field!(realtime_transcription_language);
    field!(realtime_font_size);
    field!(realtime_transcription_size);
    field!(realtime_translation_size);
    field!(realtime_audio_source);
    field!(realtime_target_language);
    field!(tts_method);
    field!(tts_voice);
    field!(tts_speed);
    field!(tts_gemini_live_model);
    field!(tts_output_device);
    field!(tts_language_conditions);
    field!(edge_tts_settings);
    field!(tts_playground);
    field!(show_favorite_bubble);
    field!(favorite_bubble_position);
    field!(favorites_keep_open);
    field!(favorite_bubble_size);
    field!(clear_webview_on_startup);
    field!(screen_record_hotkeys);
    field!(computer_control_hotkeys);
    field!(screen_record_window_size);
    field!(translation_gummy);
    field!(screen_translate);
    field!(live_translate);

    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialized_config_round_trips_through_sectioned_decoder() {
        let config = Config::default();
        let encoded = serde_json::to_string(&config).unwrap();
        let decoded: Config = serde_json::from_str(&encoded).unwrap();

        assert_eq!(decoded.ui_language, config.ui_language);
        assert_eq!(decoded.presets.len(), config.presets.len());
        assert_eq!(
            decoded.favorite_overlay_opacity,
            config.favorite_overlay_opacity
        );
        assert_eq!(decoded.screen_translate, config.screen_translate);
    }

    #[test]
    fn absent_and_unknown_fields_preserve_defaults() {
        let decoded: Config =
            serde_json::from_str(r#"{"future_field":true,"graphics_mode":"minimal"}"#).unwrap();
        let defaults = Config::default();

        assert_eq!(decoded.ui_language, defaults.ui_language);
        assert_eq!(decoded.presets.len(), defaults.presets.len());
        assert!(
            !serde_json::to_value(decoded)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("graphics_mode")
        );
    }

    #[test]
    fn a_file_with_the_removed_conversation_limit_still_loads() {
        let old = r#"{"cc_max_memory_items":35,"max_history_items":70}"#;
        let decoded: Config = serde_json::from_str(old).unwrap();

        assert_eq!(decoded.max_history_items, 70);
        let saved = serde_json::to_value(decoded).unwrap();
        assert!(saved.get("cc_max_memory_items").is_none());
    }

    #[test]
    fn legacy_bilingual_relay_settings_load_as_translation_gummy() {
        let legacy = r#"{"bilingual_relay":{"first":{"language":"French"},
            "second":{"language":"Japanese","tone":"casual"},"guide_seen":true}}"#;
        let decoded: Config = serde_json::from_str(legacy).unwrap();

        assert_eq!(decoded.translation_gummy.first.language, "French");
        assert_eq!(decoded.translation_gummy.second.language, "Japanese");
        assert_eq!(decoded.translation_gummy.second.tone, "casual");
        assert!(decoded.translation_gummy.guide_seen);
        let saved = serde_json::to_value(decoded).unwrap();
        assert!(saved.get("bilingual_relay").is_none());
        assert_eq!(saved["translation_gummy"]["first"]["language"], "French");
    }

    #[test]
    fn current_translation_gummy_key_wins_over_legacy_name() {
        let both = r#"{"translation_gummy":{"first":{"language":"German"}},
            "bilingual_relay":{"first":{"language":"French"}}}"#;
        let decoded: Config = serde_json::from_str(both).unwrap();

        assert_eq!(decoded.translation_gummy.first.language, "German");
    }

    #[test]
    fn malformed_known_field_is_not_silently_ignored() {
        let error =
            serde_json::from_str::<Config>(r#"{"favorite_overlay_opacity":"opaque"}"#).unwrap_err();
        assert!(error.to_string().contains("favorite_overlay_opacity"));
    }
}
