use std::collections::BTreeSet;

use super::refresh::{fingerprint, refresh_prompts};
use super::{CATALOG, StepKind, default_preset, get_default_presets, model_constant};
use crate::config::get_all_languages;
use crate::model_config::{PRESET_SEARCH_MODEL_ID, get_model_by_id};

#[test]
fn every_built_in_is_named_once_and_in_every_ui_language() {
    let mut ids = BTreeSet::new();
    for built_in in &CATALOG.presets {
        assert!(ids.insert(&built_in.id), "{} is there twice", built_in.id);
        assert!(built_in.id.starts_with("preset_"), "{}", built_in.id);
        let languages: Vec<_> = built_in.names.keys().collect();
        assert_eq!(languages, ["en", "ko", "vi"], "{}", built_in.id);
        assert!(built_in.names.values().all(|name| !name.trim().is_empty()));
        assert!(!built_in.platforms.is_empty(), "{}", built_in.id);
    }
}

#[test]
fn every_shared_prompt_exists_and_is_used() {
    let used: BTreeSet<_> = steps()
        .filter_map(|(_, step)| step.prompt.clone())
        .collect();
    let written: BTreeSet<_> = CATALOG.prompts.keys().cloned().collect();
    assert_eq!(used, written);
}

#[test]
fn every_step_names_a_known_model_language_and_rendering() {
    let languages = get_all_languages();
    for (id, step) in steps() {
        let model = model_constant(&step.model).unwrap_or(&step.model);
        assert_eq!(step.kind == StepKind::Input, model.is_empty(), "{id}");
        assert!(
            model.is_empty() || get_model_by_id(model).is_some(),
            "{id}: {model}"
        );
        if let Some(language) = &step.language {
            let language = CATALOG.language(language);
            assert!(
                language == "Auto" || languages.contains(&language),
                "{id}: {language}"
            );
        }
        if let Some(render) = step.render.as_deref() {
            assert_eq!(render, "markdown", "{id}: the default need not be written");
        }
    }
}

#[test]
fn connections_reach_every_step() {
    for built_in in &CATALOG.presets {
        assert_eq!(
            built_in.steps.is_empty(),
            built_in.master,
            "{}",
            built_in.id
        );
        if built_in.connections.is_empty() {
            continue;
        }
        let mut reached = BTreeSet::from([0]);
        while let Some(&(_, to)) = built_in
            .connections
            .iter()
            .find(|(from, to)| reached.contains(from) && !reached.contains(to))
        {
            reached.insert(to);
        }
        assert!(
            reached.iter().copied().eq(0..built_in.steps.len()),
            "{}",
            built_in.id
        );
    }
}

fn steps() -> impl Iterator<Item = (&'static str, &'static super::Step)> {
    CATALOG.presets.iter().flat_map(|built_in| {
        built_in
            .steps
            .iter()
            .map(|step| (built_in.id.as_str(), step))
    })
}

#[test]
fn continuous_device_transcription_matches_shared_contract() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../parity-fixtures/preset-system/audio-runtime.json"
    ))
    .unwrap();
    let contract = &fixture["continuous_device_preset"];
    let id = contract["preset_id"].as_str().unwrap();
    let preset = default_preset(id);
    assert_eq!(
        super::preset_name(id, "vi").unwrap(),
        contract["name_vi"].as_str().unwrap()
    );
    assert_eq!(
        preset.blocks[0].model,
        contract["model_id"].as_str().unwrap()
    );
    assert!(preset.auto_paste && !preset.auto_stop_recording);
    assert_eq!(preset.audio_source, "device");
}

#[test]
fn make_game_allows_game_appropriate_input() {
    let prompt = &default_preset("preset_make_game").blocks[0].prompt;
    assert!(prompt.contains("keyboard, mouse or pointer, touch, or a combination"));
    assert!(prompt.contains("after a click or tap"));
}

#[test]
fn built_in_search_blocks_authorize_search_explicitly() {
    let presets = get_default_presets();
    let blocks = || presets.iter().flat_map(|preset| &preset.blocks);
    assert!(blocks().any(|block| block.search_enabled));
    for block in blocks() {
        assert_eq!(
            block.search_enabled,
            block.model == PRESET_SEARCH_MODEL_ID,
            "{}",
            block.id
        );
    }
}

#[test]
fn only_region_translation_starts_with_a_hotkey() {
    for preset in get_default_presets() {
        let expected = match preset.id.as_str() {
            "preset_translate" => vec![crate::config::Hotkey::new(192, 0)],
            _ => vec![],
        };
        assert_eq!(preset.hotkeys, expected, "{}", preset.id);
    }
}

#[test]
fn a_released_prompt_can_always_be_recognized_later() {
    for (name, prompt) in &CATALOG.prompts {
        let mark = fingerprint(&prompt.text());
        assert!(
            CATALOG.shipped_prompts.contains(&mark),
            "{name}: add \"{mark}\" to shipped_prompts in catalog/presets.json and keep the old ones"
        );
    }
}

#[test]
fn a_saved_prompt_follows_the_current_one_until_the_user_writes_their_own() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../parity-fixtures/preset-system/prompt-refresh.json"
    ))
    .unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let id = case["preset_id"].as_str().unwrap();
        let mut saved = default_preset(if id.starts_with("preset_") {
            id
        } else {
            "preset_translate"
        });
        let current = saved.blocks[0].prompt.clone();
        saved.id = id.to_string();
        saved.blocks[0].prompt = case["saved"].as_str().unwrap().to_string();
        saved.blocks[0].selected_language = "Japanese".to_string();
        saved.blocks[0].model = "my-model".to_string();
        if case["extra_step"] == true {
            saved.blocks.push(saved.blocks[0].clone());
        }
        let mut expected = saved.clone();
        if case["current"] == true {
            expected.blocks[0].prompt = current;
        }
        refresh_prompts(&mut saved);
        let settings = |preset| serde_json::to_value(preset).unwrap();
        assert_eq!(settings(&saved), settings(&expected), "{}", case["name"]);
    }
}
