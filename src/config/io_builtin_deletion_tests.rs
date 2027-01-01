use super::migrate_config;
use crate::config::Config;
use crate::config::types::PresetProfile;

fn builtin_ids(config: &Config) -> Vec<String> {
    config
        .presets
        .iter()
        .filter(|preset| preset.is_builtin())
        .map(|preset| preset.id.clone())
        .collect()
}

#[test]
fn deleted_builtins_stay_deleted_across_startups_in_every_profile() {
    let mut config = Config::default();
    migrate_config(&mut config);
    let all_builtins = builtin_ids(&config);
    assert!(all_builtins.len() > 2);
    let kept = all_builtins[0].clone();

    let curated: Vec<_> = config
        .presets
        .iter()
        .filter(|preset| !preset.is_builtin() || preset.id == kept)
        .cloned()
        .collect();
    config.presets = curated.clone();
    config.active_preset_idx = 0;
    config.preset_profiles = vec![
        PresetProfile::new_default(curated.clone(), 0),
        PresetProfile::new_default(curated, 0),
    ];

    let saved = serde_json::to_string(&config).unwrap();
    let mut reloaded: Config = serde_json::from_str(&saved).unwrap();
    migrate_config(&mut reloaded);

    assert_eq!(builtin_ids(&reloaded), vec![kept.clone()]);
    for profile in &reloaded.preset_profiles {
        let ids: Vec<_> = profile
            .presets
            .iter()
            .filter(|preset| preset.is_builtin())
            .map(|preset| preset.id.clone())
            .collect();
        assert_eq!(ids, vec![kept.clone()]);
    }
}

#[test]
fn builtins_new_since_the_last_startup_are_still_offered() {
    let mut config = Config::default();
    migrate_config(&mut config);
    let newest = config
        .offered_builtin_preset_ids
        .pop()
        .expect("built-in presets are recorded as offered");
    config.presets.retain(|preset| preset.id != newest);
    config.sync_active_profile_from_presets();

    migrate_config(&mut config);

    assert!(config.presets.iter().any(|preset| preset.id == newest));
    assert!(config.offered_builtin_preset_ids.contains(&newest));
}

#[test]
fn the_offline_text_preset_joins_saved_presets_without_changing_them() {
    const OFFLINE: &str = "preset_ocr_offline";
    let mut config = Config::default();
    migrate_config(&mut config);
    // Settings saved by a version without it, with an edited neighbour.
    config.offered_builtin_preset_ids.retain(|id| id != OFFLINE);
    config.presets.retain(|preset| preset.id != OFFLINE);
    let ocr = config.presets.iter_mut().find(|it| it.id == "preset_ocr");
    let ocr = ocr.expect("the online preset stays");
    ocr.is_favorite = true;
    ocr.blocks[0].model = "my-model".to_string();
    ocr.blocks[0].prompt = "my words".to_string();
    config.sync_active_profile_from_presets();
    let saved = serde_json::to_value(&config.presets).unwrap();

    migrate_config(&mut config);
    let (added, kept): (Vec<_>, Vec<_>) = config
        .presets
        .iter()
        .partition(|preset| preset.id == OFFLINE);
    assert_eq!(serde_json::to_value(kept).unwrap(), saved);
    assert_eq!(added.len(), 1);
    let ids = builtin_ids(&config);
    let at = ids.iter().position(|id| id == OFFLINE).unwrap();
    assert_eq!(
        ids[at - 1],
        "preset_ocr",
        "it stands next to the online one"
    );
    let block = &added[0].blocks[0];
    assert!(block.auto_copy && !block.show_overlay && block.prompt.is_empty());

    config.presets.retain(|preset| preset.id != OFFLINE);
    config.sync_active_profile_from_presets();
    migrate_config(&mut config);
    assert!(config.presets.iter().all(|preset| preset.id != OFFLINE));
}

#[test]
fn presets_an_older_version_appended_move_to_their_place_only_once() {
    const LATER: [&str; 4] = [
        "preset_explain_region",
        "preset_summarize_text",
        "preset_reply_as_follows",
        "preset_take_notes",
    ];
    let mut config = Config::default();
    migrate_config(&mut config);
    let shipped = builtin_ids(&config);
    let is_later = |id: &String| LATER.contains(&id.as_str());
    config.presets.sort_by_key(|preset| is_later(&preset.id));
    config.offered_builtin_preset_ids.sort_by_key(is_later);
    config.active_preset_idx = config.presets.len() - 1;
    config.sync_active_profile_from_presets();

    // What the older version saved does not know the new field.
    let mut saved = serde_json::to_value(&config).unwrap();
    saved
        .as_object_mut()
        .unwrap()
        .remove("appended_presets_placed");
    let mut reloaded: Config = serde_json::from_value(saved).unwrap();
    migrate_config(&mut reloaded);
    assert_eq!(builtin_ids(&reloaded), shipped);
    assert_eq!(
        reloaded.presets[reloaded.active_preset_idx].id,
        "preset_take_notes"
    );
    let profile = &reloaded.preset_profiles[0];
    assert_eq!(profile.active_preset_idx, reloaded.active_preset_idx);

    // Somebody puts them back down. That is their choice now.
    reloaded.presets.sort_by_key(|preset| is_later(&preset.id));
    reloaded.sync_active_profile_from_presets();
    let chosen = builtin_ids(&reloaded);
    let saved = serde_json::to_string(&reloaded).unwrap();
    let mut reloaded: Config = serde_json::from_str(&saved).unwrap();
    migrate_config(&mut reloaded);
    assert_eq!(builtin_ids(&reloaded), chosen);
}
