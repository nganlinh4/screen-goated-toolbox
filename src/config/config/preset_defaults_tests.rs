use super::{
    builtin_preset_model_defaults, changed_model_slots, current_recommendation_baseline,
    preset_model_defaults,
};
use crate::config::preset::get_default_presets;
use crate::config::types::{
    CustomModelDefinition, PendingPresetModelUpdate, PresetProfile, RecommendationBaseline,
    RecommendedProviderDefaults,
};
use crate::config::{Config, Hotkey, Preset};

fn hotkey(code: u32) -> Hotkey {
    Hotkey::new(code, crate::hotkey::MOD_CONTROL)
}

#[test]
fn comparison_only_detects_existing_default_model_changes() {
    let mut defaults = get_default_presets();
    let baseline_models = builtin_preset_model_defaults();
    assert!(changed_model_slots(&baseline_models, &builtin_preset_model_defaults()).is_empty());

    defaults[0].name.push_str(" user name");
    defaults[0].hotkeys.push(hotkey(0x41));
    defaults[0].blocks[0].prompt.push_str(" user prompt");
    assert!(changed_model_slots(&baseline_models, &preset_model_defaults(&defaults)).is_empty());

    defaults[0].blocks[0].model.push_str("-changed");
    assert_eq!(
        changed_model_slots(&baseline_models, &preset_model_defaults(&defaults)).len(),
        1
    );

    let mut with_new_preset = defaults;
    let added = Preset {
        id: "preset_new-after-update".to_string(),
        ..Default::default()
    };
    with_new_preset.push(added);
    assert_eq!(
        changed_model_slots(&baseline_models, &preset_model_defaults(&with_new_preset)).len(),
        1,
        "a new preset must not create another migration"
    );
}

#[test]
fn prompt_waits_for_target_and_consumes_identical_models() {
    let models = builtin_preset_model_defaults();
    let mut config = Config {
        pending_preset_model_update: Some(PendingPresetModelUpdate {
            target_version: "2.0.0".to_string(),
            previous_models: models,
            previous_model_priority_chains: Some(Default::default()),
            previous_recommended_provider_defaults: Some(Default::default()),
        }),
        ..Default::default()
    };

    assert!(!config.prepare_preset_model_update_prompt("1.9.9").unwrap());
    assert!(config.pending_preset_model_update.is_some());
    assert!(!config.prepare_preset_model_update_prompt("2.0.0").unwrap());
    assert!(config.pending_preset_model_update.is_none());
}

#[test]
fn staging_snapshots_provider_and_priority_recommendations() {
    let mut config = Config::default();
    config
        .mark_staged_preset_model_update("2.0.0".to_string())
        .unwrap();
    let pending = config.pending_preset_model_update.unwrap();
    assert_eq!(pending.previous_models, builtin_preset_model_defaults());
    assert_eq!(
        pending.previous_model_priority_chains,
        Some(Default::default())
    );
    assert_eq!(
        pending.previous_recommended_provider_defaults,
        Some(RecommendedProviderDefaults::default())
    );
}

#[test]
fn prompt_appears_for_changed_models_at_or_after_target() {
    for current in ["2.0.0", "2.1.0"] {
        let mut previous_models = builtin_preset_model_defaults();
        previous_models
            .values_mut()
            .find_map(|blocks| blocks.first_mut())
            .unwrap()
            .1
            .push_str("-old");
        let mut config = Config {
            pending_preset_model_update: Some(PendingPresetModelUpdate {
                target_version: "2.0.0".to_string(),
                previous_models,
                previous_model_priority_chains: Some(Default::default()),
                previous_recommended_provider_defaults: Some(Default::default()),
            }),
            ..Default::default()
        };

        assert!(config.prepare_preset_model_update_prompt(current).unwrap());
        assert!(config.pending_preset_model_update.is_some());
    }
}

#[test]
fn prompt_appears_when_only_model_priority_defaults_changed() {
    let previous_priorities = crate::config::ModelPriorityChains {
        image_to_text: vec!["previous-image-priority".to_string()],
        ..Default::default()
    };
    let mut config = Config {
        pending_preset_model_update: Some(PendingPresetModelUpdate {
            target_version: "2.0.0".to_string(),
            previous_models: builtin_preset_model_defaults(),
            previous_model_priority_chains: Some(previous_priorities),
            previous_recommended_provider_defaults: Some(Default::default()),
        }),
        ..Default::default()
    };

    assert!(config.prepare_preset_model_update_prompt("2.0.0").unwrap());
    assert!(config.pending_preset_model_update.is_some());
}

#[test]
fn prompt_appears_when_only_recommended_provider_defaults_changed() {
    let mut previous_providers = RecommendedProviderDefaults::default();
    previous_providers.use_openrouter = !previous_providers.use_openrouter;
    let mut config = Config {
        pending_preset_model_update: Some(PendingPresetModelUpdate {
            target_version: "2.0.0".to_string(),
            previous_models: builtin_preset_model_defaults(),
            previous_model_priority_chains: Some(Default::default()),
            previous_recommended_provider_defaults: Some(previous_providers),
        }),
        ..Default::default()
    };

    assert!(config.prepare_preset_model_update_prompt("2.0.0").unwrap());
    assert!(config.pending_preset_model_update.is_some());
}

#[test]
fn marker_without_priority_or_provider_baselines_remains_compatible() {
    let marker: PendingPresetModelUpdate = serde_json::from_value(serde_json::json!({
        "target_version": "2.0.0",
        "previous_models": {}
    }))
    .unwrap();
    assert!(marker.previous_model_priority_chains.is_none());
    assert!(marker.previous_recommended_provider_defaults.is_none());
}

#[test]
fn legacy_marker_apply_still_enables_recommended_providers_additively() {
    let marker: PendingPresetModelUpdate = serde_json::from_value(serde_json::json!({
        "target_version": "2.0.0",
        "previous_models": {}
    }))
    .unwrap();
    let mut config = Config {
        use_openrouter: false,
        use_ollama: true,
        pending_preset_model_update: Some(marker),
        ..Default::default()
    };
    assert!(RecommendedProviderDefaults::default().use_openrouter);
    config.finish_preset_model_update(true);

    assert!(config.use_openrouter);
    assert!(
        config.use_ollama,
        "an extra user-enabled provider must remain enabled"
    );
}

#[test]
fn fresh_default_config_never_prompts_and_manual_upgrade_prompts_once() {
    let mut fresh = Config::default();
    assert!(!fresh.prepare_preset_model_update_prompt("5.8.0").unwrap());
    assert!(fresh.pending_preset_model_update.is_none());

    let defaults = get_default_presets();
    let current_model = defaults[0].blocks[0].model.clone();
    let old_model = format!("{current_model}-old");
    let mut older_baseline = current_recommendation_baseline();
    older_baseline.models.get_mut(&defaults[0].id).unwrap()[0].1 = old_model.clone();

    let mut manual_apply = Config {
        recommendation_baseline: Some(older_baseline.clone()),
        ..Default::default()
    };
    manual_apply.presets[0].blocks[0].model = old_model.clone();
    manual_apply.preset_profiles[0].presets[0].blocks[0].model = old_model.clone();
    manual_apply.presets[1].blocks[0].model = "user-kept-slot".to_string();
    manual_apply.preset_profiles[0].presets[1].blocks[0].model = "user-kept-slot".to_string();

    assert!(
        manual_apply
            .prepare_preset_model_update_prompt("5.8.0")
            .unwrap()
    );
    assert!(manual_apply.pending_preset_model_update.is_some());
    assert_eq!(manual_apply.finish_preset_model_update(true), 1);
    assert_eq!(manual_apply.presets[0].blocks[0].model, current_model);
    assert_eq!(
        manual_apply.presets[1].blocks[0].model, "user-kept-slot",
        "unchanged built-in slots must keep user selection"
    );
    assert_eq!(
        manual_apply.recommendation_baseline,
        Some(current_recommendation_baseline())
    );
    assert!(
        !manual_apply
            .prepare_preset_model_update_prompt("5.8.0")
            .unwrap()
    );

    let mut manual_skip = Config {
        recommendation_baseline: Some(older_baseline),
        ..Default::default()
    };
    manual_skip.presets[0].blocks[0].model = old_model.clone();
    manual_skip.preset_profiles[0].presets[0].blocks[0].model = old_model.clone();
    assert!(
        manual_skip
            .prepare_preset_model_update_prompt("5.8.0")
            .unwrap()
    );
    assert_eq!(manual_skip.finish_preset_model_update(false), 0);
    assert_eq!(manual_skip.presets[0].blocks[0].model, old_model);
    assert_eq!(
        manual_skip.recommendation_baseline,
        Some(current_recommendation_baseline())
    );
    assert!(
        !manual_skip
            .prepare_preset_model_update_prompt("5.8.0")
            .unwrap()
    );
}

#[test]
fn legacy_pre_baseline_config_without_changes_silently_records_baseline() {
    let mut raw = serde_json::to_value(Config::default()).unwrap();
    raw.as_object_mut()
        .unwrap()
        .remove("recommendation_baseline");
    let mut config: Config = serde_json::from_value(raw).unwrap();
    assert!(config.recommendation_baseline.is_none());

    // Extra user-enabled provider and a user custom/Ollama model on a built-in
    // must not trigger a spurious upgrade modal.
    config.use_ollama = true;
    config.custom_models.push(CustomModelDefinition {
        id: "custom-user-model".to_string(),
        ..Default::default()
    });
    config.presets[0].blocks[0].model = "custom-user-model".to_string();
    config.preset_profiles[0].presets[0].blocks[0].model = "custom-user-model".to_string();
    config.presets[1].blocks[0].model = "ollama-local-vision".to_string();
    config.preset_profiles[0].presets[1].blocks[0].model = "ollama-local-vision".to_string();

    assert!(!config.prepare_preset_model_update_prompt("5.8.0").unwrap());
    assert!(config.pending_preset_model_update.is_none());
    assert_eq!(
        config.recommendation_baseline,
        Some(current_recommendation_baseline())
    );
}

#[test]
fn legacy_pre_baseline_config_with_stale_catalog_model_offers_update_and_keeps_custom_models() {
    let mut raw = serde_json::to_value(Config::default()).unwrap();
    raw.as_object_mut()
        .unwrap()
        .remove("recommendation_baseline");
    let mut config: Config = serde_json::from_value(raw).unwrap();
    assert!(config.recommendation_baseline.is_none());

    let current_first = config.presets[0].blocks[0].model.clone();
    config.presets[0].blocks[0].model = "stale-catalog-model".to_string();
    config.preset_profiles[0].presets[0].blocks[0].model = "stale-catalog-model".to_string();
    config.presets[1].blocks[0].model = "ollama-my-model".to_string();
    config.preset_profiles[0].presets[1].blocks[0].model = "ollama-my-model".to_string();
    config.use_nvidia = false;
    config.use_ollama = true;

    assert!(config.prepare_preset_model_update_prompt("5.8.0").unwrap());
    assert!(config.pending_preset_model_update.is_some());
    // Unresolved modal stays pending across restarts until the user chooses.
    assert!(config.prepare_preset_model_update_prompt("5.8.0").unwrap());

    assert_eq!(config.finish_preset_model_update(true), 1);
    assert_eq!(config.presets[0].blocks[0].model, current_first);
    assert_eq!(config.presets[1].blocks[0].model, "ollama-my-model");
    assert!(config.use_nvidia);
    assert!(config.use_ollama);
    assert_eq!(
        config.recommendation_baseline,
        Some(RecommendationBaseline {
            models: builtin_preset_model_defaults(),
            model_priority_chains: Default::default(),
            recommended_provider_defaults: RecommendedProviderDefaults::default(),
        })
    );
    assert!(!config.prepare_preset_model_update_prompt("5.8.0").unwrap());
}

#[test]
fn manual_restore_replaces_profiles_and_custom_presets_but_keeps_active_user_state() {
    let defaults = Config::default();
    let mut edited_builtin = defaults.presets[0].clone();
    edited_builtin.name = "User-edited built-in".to_string();
    edited_builtin.hotkeys = vec![hotkey(0x41)];
    edited_builtin.is_favorite = !defaults.presets[0].is_favorite;
    let custom = Preset {
        id: "custom-workflow".to_string(),
        name: "Custom workflow".to_string(),
        hotkeys: vec![hotkey(0x42)],
        ..Default::default()
    };
    let profile = PresetProfile {
        id: "profile-user".to_string(),
        name: "User profile".to_string(),
        presets: vec![edited_builtin.clone(), custom.clone()],
        active_preset_idx: 1,
    };
    let mut config = Config {
        presets: profile.presets.clone(),
        active_preset_idx: 1,
        preset_profiles: vec![profile],
        screen_record_hotkeys: vec![hotkey(0x43)],
        computer_control_hotkeys: vec![hotkey(0x44)],
        ..Default::default()
    };
    config.translation_gummy.hotkey = Some(hotkey(0x45));
    config.translation_gummy.hotkeys = vec![hotkey(0x46)];
    let global_hotkeys = (
        config.screen_record_hotkeys.clone(),
        config.computer_control_hotkeys.clone(),
        config.translation_gummy.hotkey.clone(),
        config.translation_gummy.hotkeys.clone(),
    );

    config.restore_presets_and_profiles_preserving_user_state(&defaults);

    assert_eq!(
        config.active_preset_profile_idx,
        defaults.active_preset_profile_idx
    );
    assert_eq!(config.active_preset_idx, defaults.active_preset_idx);
    assert_eq!(config.preset_profiles.len(), defaults.preset_profiles.len());
    assert_eq!(config.preset_profiles[0].id, defaults.preset_profiles[0].id);
    assert_eq!(
        config.preset_profiles[0].name,
        defaults.preset_profiles[0].name
    );
    assert!(config.presets.iter().all(|preset| preset.id != custom.id));
    let restored = config
        .presets
        .iter()
        .find(|preset| preset.id == edited_builtin.id)
        .unwrap();
    assert_eq!(restored.name, defaults.presets[0].name);
    assert_eq!(restored.hotkeys, edited_builtin.hotkeys);
    assert_eq!(restored.is_favorite, edited_builtin.is_favorite);
    let restored_in_profile = config.preset_profiles[0]
        .presets
        .iter()
        .find(|preset| preset.id == edited_builtin.id)
        .unwrap();
    assert_eq!(restored_in_profile.hotkeys, edited_builtin.hotkeys);
    assert_eq!(restored_in_profile.is_favorite, edited_builtin.is_favorite);
    for restored_default in config
        .presets
        .iter()
        .filter(|preset| preset.id != edited_builtin.id)
    {
        let expected = defaults
            .presets
            .iter()
            .find(|preset| preset.id == restored_default.id)
            .unwrap();
        assert_eq!(restored_default.hotkeys, expected.hotkeys);
        assert_eq!(restored_default.is_favorite, expected.is_favorite);
    }
    assert_eq!(
        global_hotkeys,
        (
            config.screen_record_hotkeys,
            config.computer_control_hotkeys,
            config.translation_gummy.hotkey,
            config.translation_gummy.hotkeys,
        )
    );
}

#[test]
fn individual_preset_restore_keeps_hotkeys_and_favorite_star() {
    let defaults = get_default_presets();
    let mut preset = defaults[0].clone();
    preset.hotkeys = vec![hotkey(0x47)];
    preset.is_favorite = !defaults[0].is_favorite;
    preset.blocks.clear();
    let expected_favorite = preset.is_favorite;

    preset.replace_config_preserving_user_state(&defaults[0]);

    assert_eq!(
        serde_json::to_value(&preset.blocks).unwrap(),
        serde_json::to_value(&defaults[0].blocks).unwrap()
    );
    assert_eq!(preset.hotkeys, vec![hotkey(0x47)]);
    assert_eq!(preset.is_favorite, expected_favorite);
}

#[test]
fn update_applies_models_priorities_and_recommended_provider_activation_only() {
    let defaults = get_default_presets();
    let current_model = defaults[0].blocks[0].model.clone();
    let old_model = format!("{current_model}-previous");
    let mut previous_models = builtin_preset_model_defaults();
    previous_models.get_mut(&defaults[0].id).unwrap()[0].1 = old_model.clone();

    let mut inherited = defaults[0].clone();
    inherited.name = "User preset name".to_string();
    inherited.blocks[0].model = old_model.clone();
    inherited.blocks[0].prompt = "User prompt".to_string();
    inherited.hotkeys = vec![hotkey(0x48)];
    inherited.is_favorite = true;

    let mut overridden = inherited.clone();
    overridden.blocks[0].model = "user-selected-model".to_string();
    overridden.hotkeys = vec![hotkey(0x49)];

    let mut custom = overridden.clone();
    custom.id = "custom-preset".to_string();
    custom.blocks[0].model = "custom-preset-model".to_string();

    let marker = PendingPresetModelUpdate {
        target_version: "2.0.0".to_string(),
        previous_models,
        previous_model_priority_chains: Some(Default::default()),
        previous_recommended_provider_defaults: Some(Default::default()),
    };
    let mut base = Config {
        presets: vec![inherited.clone(), custom.clone()],
        preset_profiles: vec![
            PresetProfile {
                id: "profile-inherited".to_string(),
                name: "Inherited".to_string(),
                presets: vec![inherited, custom.clone()],
                active_preset_idx: 0,
            },
            PresetProfile {
                id: "profile-overridden".to_string(),
                name: "Overridden".to_string(),
                presets: vec![overridden, custom],
                active_preset_idx: 0,
            },
        ],
        pending_preset_model_update: Some(marker),
        screen_record_hotkeys: vec![hotkey(0x50)],
        computer_control_hotkeys: vec![hotkey(0x51)],
        ..Default::default()
    };
    base.translation_gummy.hotkey = Some(hotkey(0x52));
    base.translation_gummy.hotkeys = vec![hotkey(0x53)];
    base.use_groq = false;
    base.use_gemini = false;
    base.use_openrouter = false;
    base.use_ollama = true;
    base.model_priority_chains.image_to_text = vec!["custom-image-priority".to_string()];
    base.model_priority_chains.text_to_text = vec!["custom-text-priority".to_string()];

    let mut expected_skipped = base.clone();
    expected_skipped.pending_preset_model_update = None;
    let mut skipped = base.clone();
    assert_eq!(skipped.finish_preset_model_update(false), 0);
    assert_eq!(
        serde_json::to_value(&skipped).unwrap(),
        serde_json::to_value(&expected_skipped).unwrap(),
        "declining must only consume the one-time marker"
    );

    let mut expected_applied = base.clone();
    expected_applied.pending_preset_model_update = None;
    expected_applied.presets[0].blocks[0].model = current_model.clone();
    expected_applied.preset_profiles[0].presets[0].blocks[0].model = current_model.clone();
    expected_applied.preset_profiles[1].presets[0].blocks[0].model = current_model;
    expected_applied.model_priority_chains = Default::default();
    let recommended = RecommendedProviderDefaults::default();
    expected_applied.use_groq |= recommended.use_groq;
    expected_applied.use_gemini |= recommended.use_gemini;
    expected_applied.use_openrouter |= recommended.use_openrouter;
    expected_applied.use_nvidia |= recommended.use_nvidia;
    expected_applied.use_ollama |= recommended.use_ollama;
    assert!(
        expected_applied.use_ollama,
        "applying recommendations must not disable an extra provider"
    );
    let mut applied = base;
    assert_eq!(applied.finish_preset_model_update(true), 2);
    assert_eq!(
        serde_json::to_value(&applied).unwrap(),
        serde_json::to_value(&expected_applied).unwrap(),
        "applying must update only model recommendations and additive provider activation"
    );
}
