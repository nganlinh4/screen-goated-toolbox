use super::{apply_selected_config_defaults_from, render_restore_defaults_modal};
use crate::config::types::{PendingPresetModelUpdate, PresetProfile};
use crate::config::{Config, Hotkey, Preset, RestoreDefaultsSelection, ThemeMode};
use crate::gui::locale::LocaleText;
use crate::gui::startup::Startup;
use eframe::egui;
use std::collections::BTreeSet;

const ALWAYS_KEPT: &[&str] = &[
    "api_key",
    "gemini_api_key",
    "openrouter_api_key",
    "nvidia_api_key",
    "ui_language",
    "use_groq",
    "use_gemini",
    "use_openrouter",
    "use_nvidia",
    "use_ollama",
    "ollama_base_url",
    "custom_models",
    "restore_defaults_selection",
    "max_history_items",
    "max_creation_items",
    "max_screen_record_projects",
    "auto_delete_recorded_projects",
    "max_screen_record_recent_uploads",
    "pending_preset_model_update",
    "recommendation_baseline",
    // Startup bookkeeping: which built-ins were already offered, so a deleted
    // built-in is not re-added. Restoring presets brings every built-in back.
    "offered_builtin_preset_ids",
    "appended_presets_placed",
    "screen_record_hotkeys",
    "computer_control_hotkeys",
    "result_controls_discovery_pulse_count",
];
const PRESETS: &[&str] = &[
    "presets",
    "active_preset_idx",
    "preset_profiles",
    "active_preset_profile_idx",
];
const APP: &[&str] = &[
    "theme_mode",
    "favorite_overlay_opacity",
    "start_in_tray",
    "show_startup_animation",
    "run_as_admin_on_startup",
    "run_at_startup",
    "authorized_startup_path",
    "show_favorite_bubble",
    "favorite_bubble_position",
    "favorites_keep_open",
    "favorite_bubble_size",
];
const MODELS: &[&str] = &[
    "model_priority_chains",
    "adaptive_model_priority",
    "ollama_vision_model",
    "ollama_text_model",
];
const AUDIO: &[&str] = &[
    "realtime_translation_model",
    "realtime_transcription_model",
    "realtime_custom_vocabulary",
    "realtime_transcription_language",
    "realtime_font_size",
    "realtime_transcription_size",
    "realtime_translation_size",
    "realtime_audio_source",
    "realtime_target_language",
    "tts_method",
    "tts_voice",
    "tts_speed",
    "tts_gemini_live_model",
    "tts_output_device",
    "tts_language_conditions",
    "edge_tts_settings",
    "tts_playground",
];
const SHORTCUTS: &[&str] = &[
    "screen_record_window_size",
    "screen_translate",
    "live_translate",
    "translation_gummy",
];
const LOCAL_DATA: &[&str] = &["clear_webview_on_startup"];

#[test]
fn every_config_field_has_one_restore_policy() {
    let classified: Vec<&str> = [
        ALWAYS_KEPT,
        PRESETS,
        APP,
        MODELS,
        AUDIO,
        SHORTCUTS,
        LOCAL_DATA,
    ]
    .into_iter()
    .flatten()
    .copied()
    .collect();
    let unique: BTreeSet<&str> = classified.iter().copied().collect();
    assert_eq!(
        unique.len(),
        classified.len(),
        "a config field has more than one restore policy"
    );

    let serialized = serde_json::to_value(Config::default()).unwrap();
    let actual: BTreeSet<&str> = serialized
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(actual, unique, "every Config field must be classified");
}

#[test]
fn configs_without_saved_checklist_default_to_settings_only() {
    let mut serialized = serde_json::to_value(Config::default()).unwrap();
    serialized
        .as_object_mut()
        .unwrap()
        .remove("restore_defaults_selection");

    let restored: Config = serde_json::from_value(serialized).unwrap();
    assert!(restored.restore_defaults_selection.all_settings());
    assert!(!restored.restore_defaults_selection.local_data);
}

#[path = "restore_defaults_ui_tests.rs"]
mod ui;

#[test]
fn reset_never_reduces_retention_or_discards_playground_sources() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../parity-fixtures/mobile-shell/ui-language-theme.json"
    ))
    .unwrap();
    let reset = &fixture["restoreDefaults"];
    let selection = RestoreDefaultsSelection::default();
    assert_eq!(reset["deleteLocalDataByDefault"], selection.local_data);
    assert_eq!(reset["preserveRetention"], true);
    let mut config = non_default_config();
    let before = config.clone();
    apply_selected_config_defaults_from(&mut config, selection, &Config::default());
    assert_eq!(config.max_history_items, before.max_history_items);
    assert_eq!(config.max_creation_items, before.max_creation_items);
    assert_eq!(
        config.max_screen_record_projects,
        before.max_screen_record_projects
    );
    assert_eq!(
        config.auto_delete_recorded_projects,
        before.auto_delete_recorded_projects
    );
    assert_eq!(
        config.max_screen_record_recent_uploads,
        before.max_screen_record_recent_uploads
    );
    assert_eq!(
        config.tts_playground.source_audio,
        before.tts_playground.source_audio
    );
    assert_eq!(
        config.tts_playground.draft_text,
        before.tts_playground.draft_text
    );
    assert_eq!(
        config.tts_playground.recent_clip_limit,
        before.tts_playground.recent_clip_limit
    );
    assert_eq!(
        config.translation_gummy.max_transcript_items,
        before.translation_gummy.max_transcript_items
    );
    assert!(!config.clear_webview_on_startup);
}

#[test]
fn non_default_fixture_exercises_every_resettable_config_field() {
    let defaults = serde_json::to_value(Config::default()).unwrap();
    let changed = serde_json::to_value(non_default_config()).unwrap();

    for key in [PRESETS, APP, MODELS, AUDIO, SHORTCUTS]
        .into_iter()
        .flatten()
    {
        assert_ne!(
            &changed[*key], &defaults[*key],
            "test fixture must differ for {key}"
        );
    }
}

#[test]
fn each_category_resets_only_its_owned_fields() {
    for (selection, selected_keys) in [
        (only(|selection| selection.app_settings = true), APP),
        (only(|selection| selection.model_settings = true), MODELS),
        (only(|selection| selection.audio_settings = true), AUDIO),
        (
            only(|selection| selection.shortcuts_and_mini_apps = true),
            SHORTCUTS,
        ),
    ] {
        let defaults = Config::default();
        let mut config = non_default_config();
        let before = serde_json::to_value(&config).unwrap();
        let expected_defaults = serde_json::to_value(&defaults).unwrap();

        apply_selected_config_defaults_from(&mut config, selection, &defaults);
        let actual = serde_json::to_value(&config).unwrap();

        for key in [PRESETS, APP, MODELS, AUDIO, SHORTCUTS]
            .into_iter()
            .flatten()
        {
            let expected = if selected_keys.contains(key) {
                if *key == "tts_playground" {
                    let mut expected = expected_defaults[*key].clone();
                    for kept in ["source_audio", "recent_clip_limit", "draft_text"] {
                        expected[kept] = before[*key][kept].clone();
                    }
                    assert_eq!(&actual[*key], &expected);
                    continue;
                }
                if *key == "translation_gummy" {
                    let mut expected_gummy = defaults.translation_gummy.clone();
                    expected_gummy.max_transcript_items =
                        before["translation_gummy"]["max_transcript_items"]
                            .as_u64()
                            .unwrap() as usize;
                    expected_gummy.hotkey = config.translation_gummy.hotkey.clone();
                    expected_gummy.hotkeys = config.translation_gummy.hotkeys.clone();
                    assert_eq!(
                        actual[*key],
                        serde_json::to_value(expected_gummy).unwrap(),
                        "unexpected policy for {key}"
                    );
                    continue;
                }
                if *key == "screen_translate" {
                    let mut expected_screen_translate = defaults.screen_translate.clone();
                    expected_screen_translate.hotkeys = config.screen_translate.hotkeys.clone();
                    expected_screen_translate.fullscreen_hotkeys =
                        config.screen_translate.fullscreen_hotkeys.clone();
                    assert_eq!(
                        actual[*key],
                        serde_json::to_value(expected_screen_translate).unwrap(),
                        "unexpected policy for {key}"
                    );
                    continue;
                }
                if *key == "live_translate" {
                    let mut expected_live_translate = defaults.live_translate.clone();
                    expected_live_translate.hotkeys = config.live_translate.hotkeys.clone();
                    assert_eq!(
                        actual[*key],
                        serde_json::to_value(expected_live_translate).unwrap(),
                        "unexpected policy for {key}"
                    );
                    continue;
                }
                &expected_defaults[*key]
            } else {
                &before[*key]
            };
            assert_eq!(&actual[*key], expected, "unexpected policy for {key}");
        }
        for key in ALWAYS_KEPT {
            assert_eq!(&actual[*key], &before[*key], "{key} must be kept");
        }
    }
}

#[test]
fn preset_restore_resets_all_presets_and_profiles_but_keeps_user_state() {
    let defaults = Config::default();
    let mut config = non_default_config();
    let before = config.clone();

    apply_selected_config_defaults_from(
        &mut config,
        only(|selection| selection.presets = true),
        &defaults,
    );

    assert_preset_restore_contract(&config, &before, &defaults);
    assert!(
        config
            .presets
            .iter()
            .all(|preset| preset.id != "custom-active-preset")
    );
    assert_eq!(
        config.preset_profiles.len(),
        defaults.preset_profiles.len(),
        "user-created profiles must be reset"
    );
    assert_eq!(config.screen_record_hotkeys, before.screen_record_hotkeys);
    assert_eq!(
        config.computer_control_hotkeys,
        before.computer_control_hotkeys
    );
    assert_eq!(
        config.translation_gummy.hotkey,
        before.translation_gummy.hotkey
    );
    assert_eq!(
        config.translation_gummy.hotkeys,
        before.translation_gummy.hotkeys
    );
}

#[test]
fn restoring_only_the_order_moves_presets_and_changes_nothing_in_them() {
    let defaults = Config::default();
    let mut config = non_default_config();
    config
        .presets
        .extend(defaults.presets[2..5].iter().rev().cloned());
    let active = config.presets[config.active_preset_idx].id.clone();
    let mut expected = config.presets.clone();
    expected.sort_by_key(|preset| {
        defaults
            .presets
            .iter()
            .position(|it| it.id == preset.id)
            .unwrap_or(usize::MAX)
    });
    let profiles = config.preset_profiles.len();

    let selection = only(|selection| selection.preset_order = true);
    apply_selected_config_defaults_from(&mut config, selection, &defaults);

    assert_eq!(
        serde_json::to_value(&config.presets).unwrap(),
        serde_json::to_value(&expected).unwrap()
    );
    assert_eq!(config.presets[config.active_preset_idx].id, active);
    assert_eq!(config.preset_profiles.len(), profiles);
}

#[test]
fn selecting_every_category_keeps_hotkeys_and_favorite_stars() {
    let defaults = Config::default();
    let mut config = non_default_config();
    let before = config.clone();

    apply_selected_config_defaults_from(
        &mut config,
        RestoreDefaultsSelection {
            local_data: true,
            ..Default::default()
        },
        &defaults,
    );

    assert_preset_restore_contract(&config, &before, &defaults);
    assert_eq!(config.screen_record_hotkeys, before.screen_record_hotkeys);
    assert_eq!(
        config.computer_control_hotkeys,
        before.computer_control_hotkeys
    );
    assert_eq!(
        config.translation_gummy.hotkey,
        before.translation_gummy.hotkey
    );
    assert_eq!(
        config.translation_gummy.hotkeys,
        before.translation_gummy.hotkeys
    );
    let actual = serde_json::to_value(&config).unwrap();
    let mut expected_defaults = serde_json::to_value(&defaults).unwrap();
    let before_json = serde_json::to_value(&before).unwrap();
    for kept in ["source_audio", "recent_clip_limit", "draft_text"] {
        expected_defaults["tts_playground"][kept] = before_json["tts_playground"][kept].clone();
    }
    for key in [APP, MODELS, AUDIO].into_iter().flatten() {
        assert_eq!(&actual[*key], &expected_defaults[*key], "{key} not reset");
    }
    for key in ALWAYS_KEPT {
        assert_eq!(&actual[*key], &before_json[*key], "{key} must be kept");
    }
    assert_eq!(
        actual["screen_record_window_size"],
        expected_defaults["screen_record_window_size"]
    );
    assert_eq!(
        actual["translation_gummy"]["guide_seen"],
        expected_defaults["translation_gummy"]["guide_seen"]
    );
    assert_eq!(actual["clear_webview_on_startup"], true);
}

#[test]
fn local_data_selection_only_schedules_cleanup() {
    let defaults = Config::default();
    let mut config = non_default_config();
    let before = serde_json::to_value(&config).unwrap();
    let selection = only(|selection| selection.local_data = true);

    apply_selected_config_defaults_from(&mut config, selection, &defaults);
    let actual = serde_json::to_value(&config).unwrap();

    assert_eq!(actual["clear_webview_on_startup"], true);
    for key in [ALWAYS_KEPT, PRESETS, APP, MODELS, AUDIO, SHORTCUTS]
        .into_iter()
        .flatten()
    {
        assert_eq!(&actual[*key], &before[*key], "{key} changed");
    }
}

fn only(update: impl FnOnce(&mut RestoreDefaultsSelection)) -> RestoreDefaultsSelection {
    let mut selection = RestoreDefaultsSelection::default();
    selection.set_all(false);
    update(&mut selection);
    selection
}

fn non_default_config() -> Config {
    let defaults = Config::default();
    let mut edited_builtin = defaults.presets[0].clone();
    edited_builtin.name = "Edited built-in".to_string();
    edited_builtin.blocks.clear();
    edited_builtin.hotkeys = vec![Hotkey::new(0x31, 2)];
    let custom = Preset {
        id: "custom-user-preset".to_string(),
        name: "Custom user preset".to_string(),
        hotkeys: vec![Hotkey::new(0x32, 2)],
        ..Default::default()
    };
    let first_profile = PresetProfile {
        id: "profile-first".to_string(),
        name: "First profile".to_string(),
        presets: vec![edited_builtin, custom],
        active_preset_idx: 1,
    };
    let mut second_builtin = defaults.presets[1].clone();
    second_builtin.name = "Second edited built-in".to_string();
    second_builtin.hotkeys = vec![Hotkey::new(0x33, 2)];
    second_builtin.is_favorite = !defaults.presets[1].is_favorite;
    let second_custom = Preset {
        id: "custom-active-preset".to_string(),
        name: "Active custom preset".to_string(),
        hotkeys: vec![Hotkey::new(0x34, 2)],
        is_favorite: true,
        ..Default::default()
    };
    let active_profile = PresetProfile {
        id: "profile-active".to_string(),
        name: "Active profile".to_string(),
        presets: vec![second_builtin, second_custom],
        active_preset_idx: 1,
    };
    let mut config = Config {
        api_key: "groq-secret".to_string(),
        gemini_api_key: "gemini-secret".to_string(),
        openrouter_api_key: "openrouter-secret".to_string(),
        presets: active_profile.presets.clone(),
        active_preset_idx: active_profile.active_preset_idx,
        preset_profiles: vec![first_profile, active_profile],
        active_preset_profile_idx: 1,
        theme_mode: ThemeMode::Dark,
        ui_language: "test-locale".to_string(),
        max_history_items: defaults.max_history_items + 1,
        max_creation_items: defaults.max_creation_items + 1,
        max_screen_record_projects: defaults.max_screen_record_projects + 1,
        auto_delete_recorded_projects: !defaults.auto_delete_recorded_projects,
        max_screen_record_recent_uploads: defaults.max_screen_record_recent_uploads + 1,
        favorite_overlay_opacity: 42,
        pending_preset_model_update: Some(PendingPresetModelUpdate {
            target_version: "99.0.0".to_string(),
            previous_models: Default::default(),
            previous_model_priority_chains: Some(Default::default()),
            previous_recommended_provider_defaults: Some(Default::default()),
        }),
        start_in_tray: true,
        show_startup_animation: false,
        run_as_admin_on_startup: true,
        run_at_startup: true,
        authorized_startup_path: "other.exe".to_string(),
        use_groq: false,
        use_gemini: false,
        use_openrouter: true,
        use_ollama: true,
        ollama_base_url: "http://example.test".to_string(),
        ollama_vision_model: "vision-local".to_string(),
        ollama_text_model: "text-local".to_string(),
        custom_models: vec![Default::default()],
        realtime_translation_model: "translation-model".to_string(),
        realtime_transcription_model: "transcription-model".to_string(),
        realtime_custom_vocabulary: vec!["saved term".to_string()],
        realtime_transcription_language: "fr".to_string(),
        realtime_font_size: 99,
        realtime_transcription_size: (901, 902),
        realtime_translation_size: (903, 904),
        realtime_audio_source: "mic".to_string(),
        realtime_target_language: "Korean".to_string(),
        tts_method: crate::config::TtsMethod::EdgeTTS,
        tts_voice: "changed-voice".to_string(),
        tts_speed: "Slow".to_string(),
        tts_gemini_live_model: "changed-live-model".to_string(),
        tts_output_device: "device-id".to_string(),
        tts_language_conditions: Vec::new(),
        show_favorite_bubble: true,
        favorite_bubble_position: Some((12, 34)),
        favorites_keep_open: true,
        favorite_bubble_size: 40,
        screen_record_hotkeys: vec![Hotkey::new(1, 2)],
        computer_control_hotkeys: vec![Hotkey::new(3, 4)],
        screen_record_window_size: (1111, 777),
        ..defaults
    };
    config.model_priority_chains.image_to_text.clear();
    config.model_priority_chains.text_to_text.clear();
    config.adaptive_model_priority.image_to_text = false;
    config.adaptive_model_priority.text_to_text = false;
    config
        .adaptive_model_priority
        .image_to_text_overrides
        .pin("changed-image-model");
    config
        .adaptive_model_priority
        .text_to_text_overrides
        .exclude("changed-text-model");
    config.edge_tts_settings.pitch = 10;
    config.tts_playground.draft_text = "changed draft".to_string();
    config.tts_playground.recent_clip_limit = 34;
    config.tts_playground.source_audio.source_audio_path = "source.wav".to_string();
    config.tts_playground.google_speed = "Fast".to_string();
    config.translation_gummy.max_transcript_items = 122;
    config.translation_gummy.hotkey = Some(Hotkey::new(5, 6));
    config.translation_gummy.hotkeys = vec![Hotkey::new(7, 8)];
    config.translation_gummy.guide_seen = true;
    config.screen_translate.target_language = "Korean".to_string();
    config.screen_translate.hotkeys = vec![Hotkey::new(9, 10)];
    config.screen_translate.fullscreen_hotkeys = vec![Hotkey::new(13, 14)];
    config.screen_translate.fixed_region = Some(crate::config::types::ScreenTranslateRegion {
        monitor: "display".into(),
        edges: [0, 1000, 10000, 9000],
    });
    config.live_translate.hotkeys = vec![Hotkey::new(11, 12)];
    config
}

fn assert_preset_restore_contract(config: &Config, before: &Config, defaults: &Config) {
    let mut expected_presets = defaults.presets.clone();
    preserve_expected_preset_user_state(&mut expected_presets, &before.presets);
    assert_eq!(
        serde_json::to_value(&config.presets).unwrap(),
        serde_json::to_value(expected_presets).unwrap()
    );
    assert_eq!(config.active_preset_idx, defaults.active_preset_idx);

    let mut expected_profiles = defaults.preset_profiles.clone();
    for profile in &mut expected_profiles {
        preserve_expected_preset_user_state(&mut profile.presets, &before.presets);
    }
    assert_eq!(
        serde_json::to_value(&config.preset_profiles).unwrap(),
        serde_json::to_value(expected_profiles).unwrap()
    );
    assert_eq!(
        config.active_preset_profile_idx,
        defaults.active_preset_profile_idx
    );
}

fn preserve_expected_preset_user_state(defaults: &mut [Preset], previous: &[Preset]) {
    for preset in defaults {
        if let Some(previous) = previous.iter().find(|previous| previous.id == preset.id) {
            preset.hotkeys = previous.hotkeys.clone();
            preset.is_favorite = previous.is_favorite;
        }
    }
}
