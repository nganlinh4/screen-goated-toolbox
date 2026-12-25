//! Built-in presets that are gone, and the ones that took over from them.

use crate::config::preset::defaults::is_released;
use crate::config::preset::{Preset, generate_preset_id};

struct Retired {
    id: &'static str,
    replacement: &'static str,
    /// Both write in one language that the user chooses, so the choice moves along.
    same_language: bool,
}

const RETIRED: &[Retired] = &[
    Retired {
        id: "preset_extract_retranslate",
        replacement: "preset_translate",
        same_language: false,
    },
    Retired {
        id: "preset_extract_retrans_retrans",
        replacement: "preset_translate_retranslate",
        same_language: false,
    },
    Retired {
        id: "preset_quicker_foreigner_reply",
        replacement: "preset_transcribe_retranslate",
        same_language: true,
    },
];

#[cfg(not(feature = "recorder-worker"))]
pub(super) fn is_retired(preset_id: &str) -> bool {
    RETIRED.iter().any(|retired| retired.id == preset_id)
}

/// Removes the retired presets from a list. What the user set on them goes to
/// their replacement, which comes back if the user had deleted it: the retired
/// one may have been the one in use. One with a prompt of the user's own stays,
/// as a preset of their own.
pub(super) fn replace(presets: &mut Vec<Preset>, active_idx: &mut usize, defaults: &[Preset]) {
    for rule in RETIRED {
        while let Some(retired_idx) = presets.iter().position(|preset| preset.id == rule.id) {
            if has_own_prompt(&presets[retired_idx]) {
                presets[retired_idx].id = generate_preset_id();
            } else {
                replace_one(presets, active_idx, retired_idx, rule, defaults);
            }
        }
    }
}

fn has_own_prompt(preset: &Preset) -> bool {
    let mut prompts = preset.blocks.iter().map(|block| block.prompt.as_str());
    prompts.any(|prompt| !prompt.is_empty() && !is_released(prompt))
}

fn replace_one(
    presets: &mut Vec<Preset>,
    active_idx: &mut usize,
    retired_idx: usize,
    rule: &Retired,
    defaults: &[Preset],
) {
    let default = defaults.iter().find(|preset| preset.id == rule.replacement);
    if presets.iter().all(|preset| preset.id != rule.replacement)
        && let Some(default) = default
    {
        let retired = std::mem::replace(&mut presets[retired_idx], default.clone());
        hand_over(retired, &mut presets[retired_idx], rule, default);
        return;
    }

    let was_active = *active_idx == retired_idx;
    let retired = presets.remove(retired_idx);
    if *active_idx > retired_idx {
        *active_idx -= 1;
    }
    let replacement_idx = presets
        .iter()
        .position(|preset| preset.id == rule.replacement);
    if let (Some(idx), Some(default)) = (replacement_idx, default) {
        hand_over(retired, &mut presets[idx], rule, default);
        if was_active {
            *active_idx = idx;
        }
    }
    *active_idx = (*active_idx).min(presets.len().saturating_sub(1));
}

fn hand_over(retired: Preset, replacement: &mut Preset, rule: &Retired, default: &Preset) {
    replacement.is_favorite |= retired.is_favorite;
    for hotkey in retired.hotkeys {
        if !replacement
            .hotkeys
            .iter()
            .any(|existing| existing.code == hotkey.code && existing.modifiers == hotkey.modifiers)
        {
            replacement.hotkeys.push(hotkey);
        }
    }
    let untouched = replacement
        .blocks
        .iter()
        .map(|block| &block.selected_language)
        .eq(default.blocks.iter().map(|block| &block.selected_language));
    if rule.same_language
        && untouched
        && let Some(chosen) = retired.blocks.last().map(|block| &block.selected_language)
        && !chosen.is_empty()
    {
        for block in &mut replacement.blocks {
            block.selected_language.clone_from(chosen);
            if let Some(language) = block.language_vars.get_mut("language1") {
                language.clone_from(chosen);
            }
        }
    }
}

#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests {
    use super::*;
    use crate::config::preset::get_default_presets;

    const RETIRED_ID: &str = "preset_quicker_foreigner_reply";
    const REPLACEMENT_ID: &str = "preset_transcribe_retranslate";

    fn default_preset(id: &str) -> Preset {
        let defaults = get_default_presets();
        defaults.into_iter().find(|it| it.id == id).unwrap()
    }

    fn retired_in(language: &str) -> Preset {
        let mut preset = default_preset(REPLACEMENT_ID);
        preset.id = RETIRED_ID.to_string();
        preset.blocks.remove(1);
        preset.blocks[0].selected_language = language.to_string();
        preset
    }

    fn languages(preset: &Preset) -> Vec<&str> {
        let blocks = preset.blocks.iter();
        blocks.map(|it| it.selected_language.as_str()).collect()
    }

    #[test]
    fn every_rule_leads_from_a_gone_preset_to_a_built_in() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../parity-fixtures/preset-system/catalog-overrides.json"
        ))
        .unwrap();
        let shared: Vec<_> = fixture["retired_builtins"]
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| (rule["preset_id"].clone(), rule["replacement_id"].clone()))
            .collect();
        let rules: Vec<_> = RETIRED
            .iter()
            .map(|rule| (rule.id.into(), rule.replacement.into()))
            .collect();
        assert_eq!(rules, shared);
        let defaults = get_default_presets();
        for rule in RETIRED {
            assert!(defaults.iter().all(|it| it.id != rule.id), "{}", rule.id);
            assert!(defaults.iter().any(|it| it.id == rule.replacement));
        }
    }

    #[test]
    fn the_language_that_the_user_chose_moves_along() {
        let mut presets = vec![retired_in("Japanese"), default_preset(REPLACEMENT_ID)];
        replace(&mut presets, &mut 0, &get_default_presets());
        assert_eq!(presets.len(), 1);
        assert_eq!(languages(&presets[0]), ["Japanese", "Japanese"]);
        assert_eq!(presets[0].blocks[1].language_vars["language1"], "Japanese");

        let mut own = default_preset(REPLACEMENT_ID);
        own.blocks[1].selected_language = "Thai".to_string();
        let mut presets = vec![own, retired_in("Japanese")];
        replace(&mut presets, &mut 1, &get_default_presets());
        assert_eq!(languages(&presets[0])[1], "Thai");
    }

    #[test]
    fn a_retired_preset_with_a_prompt_of_the_user_stays_as_their_own() {
        let mut own = retired_in("Japanese");
        own.name = "Quick 4NR reply 2".to_string();
        own.blocks[0].prompt = "Write it like a pirate, in {language1}.".to_string();
        let mut presets = vec![own.clone(), default_preset(REPLACEMENT_ID)];
        replace(&mut presets, &mut 0, &get_default_presets());
        assert_eq!(presets.len(), 2);
        assert!(!presets[0].is_builtin());
        assert_eq!(presets[0].name, own.name);
        assert_eq!(presets[0].blocks[0].prompt, own.blocks[0].prompt);
        assert_eq!(
            languages(&presets[1]),
            languages(&default_preset(REPLACEMENT_ID))
        );
    }

    #[test]
    fn a_deleted_replacement_comes_back_in_the_place_of_the_retired_one() {
        let mut presets = vec![
            default_preset("preset_transcribe"),
            retired_in("Japanese"),
            default_preset("preset_quick_record"),
        ];
        let mut active = 1;
        replace(&mut presets, &mut active, &get_default_presets());
        assert_eq!(active, 1);
        assert_eq!(presets.len(), 3);
        assert_eq!(presets[1].id, REPLACEMENT_ID);
        assert_eq!(languages(&presets[1]), ["Japanese", "Japanese"]);
    }
}
