use super::Config;
use crate::config::preset::{Preset, get_default_presets};
use crate::config::types::{
    ModelPriorityChains, PendingPresetModelUpdate, PresetModelDefaults, RecommendationBaseline,
    RecommendedProviderDefaults,
};
use anyhow::{Context, Result};
use semver::Version;

pub(crate) fn current_recommendation_baseline() -> RecommendationBaseline {
    RecommendationBaseline {
        models: builtin_preset_model_defaults(),
        model_priority_chains: ModelPriorityChains::default(),
        recommended_provider_defaults: RecommendedProviderDefaults::default(),
    }
}

impl Config {
    /// Record the preset model defaults compiled into the old executable. The
    /// new executable compares them before deciding whether a prompt is needed.
    pub fn mark_staged_preset_model_update(&mut self, target_version: String) -> Result<()> {
        Version::parse(&target_version)
            .with_context(|| format!("invalid staged app version {target_version:?}"))?;
        let previous_models = builtin_preset_model_defaults();
        self.pending_preset_model_update = Some(PendingPresetModelUpdate {
            target_version,
            previous_models,
            previous_model_priority_chains: Some(Default::default()),
            previous_recommended_provider_defaults: Some(Default::default()),
        });
        Ok(())
    }

    /// Return whether the new executable should offer changed preset models,
    /// priority chains, or recommended providers. Works for both in-app updates
    /// (`pending_preset_model_update`) and manual upgrades (comparing against
    /// `recommendation_baseline`, or against saved config on legacy files).
    pub fn prepare_preset_model_update_prompt(&mut self, current_version: &str) -> Result<bool> {
        let current = Version::parse(current_version)
            .with_context(|| format!("invalid current app version {current_version:?}"))?;
        let current_baseline = current_recommendation_baseline();

        if let Some(pending) = self.pending_preset_model_update.as_ref() {
            let target = Version::parse(&pending.target_version).with_context(|| {
                format!("invalid staged app version {:?}", pending.target_version)
            })?;
            if current < target {
                return Ok(false);
            }

            if !pending_has_recommendation_changes(pending, &current_baseline) {
                self.pending_preset_model_update = None;
                self.recommendation_baseline = Some(current_baseline);
                return Ok(false);
            }

            return Ok(true);
        }

        if let Some(baseline) = self.recommendation_baseline.as_ref() {
            let pending = PendingPresetModelUpdate {
                target_version: current_version.to_string(),
                previous_models: baseline.models.clone(),
                previous_model_priority_chains: Some(baseline.model_priority_chains.clone()),
                previous_recommended_provider_defaults: Some(
                    baseline.recommended_provider_defaults.clone(),
                ),
            };
            if !pending_has_recommendation_changes(&pending, &current_baseline) {
                return Ok(false);
            }
            self.pending_preset_model_update = Some(pending);
            return Ok(true);
        }

        // Config written before `recommendation_baseline` existed: inspect the
        // saved non-custom built-in models, priority chains, and provider flags.
        let Some(pending) =
            self.synthesize_legacy_recommendation_update(current_version, &current_baseline)
        else {
            self.recommendation_baseline = Some(current_baseline);
            return Ok(false);
        };
        self.pending_preset_model_update = Some(pending);
        Ok(true)
    }

    /// Replace every preset and profile with the supplied defaults. Hotkeys
    /// and favorite stars from the active preset set follow matching preset
    /// IDs into the reset configuration.
    pub fn restore_presets_and_profiles_preserving_user_state(&mut self, defaults: &Self) {
        let previous_presets = self.presets.clone();

        self.presets = defaults.presets.clone();
        restore_preset_user_state(&mut self.presets, &previous_presets);
        self.active_preset_idx = defaults.active_preset_idx;

        self.preset_profiles = defaults.preset_profiles.clone();
        for profile in &mut self.preset_profiles {
            restore_preset_user_state(&mut profile.presets, &previous_presets);
        }
        self.active_preset_profile_idx = defaults.active_preset_profile_idx;
    }

    /// Put the presets of every profile back in the shipped order and change nothing else.
    #[cfg(not(feature = "recorder-worker"))]
    pub fn restore_preset_order(&mut self, shipped: &[Preset]) {
        use crate::config::preset::order;

        order::restore(&mut self.presets, &mut self.active_preset_idx, shipped);
        for profile in &mut self.preset_profiles {
            order::restore(
                &mut profile.presets,
                &mut profile.active_preset_idx,
                shipped,
            );
        }
    }

    /// Resolve the one-time post-update choice. Applying updates changed
    /// built-in preset model slots, restores model-priority defaults, and
    /// enables recommended providers without disabling any provider.
    pub fn finish_preset_model_update(&mut self, apply_recommendations: bool) -> usize {
        let previous_models = self
            .pending_preset_model_update
            .as_ref()
            .map(|pending| pending.previous_models.clone())
            .unwrap_or_default();
        let updated = if apply_recommendations {
            let updated = self.apply_changed_builtin_preset_models(&previous_models);
            self.model_priority_chains = Default::default();
            self.enable_recommended_providers();
            updated
        } else {
            0
        };
        self.pending_preset_model_update = None;
        self.recommendation_baseline = Some(current_recommendation_baseline());
        updated
    }

    fn enable_recommended_providers(&mut self) {
        let recommended = RecommendedProviderDefaults::default();
        self.use_groq |= recommended.use_groq;
        self.use_gemini |= recommended.use_gemini;
        self.use_openrouter |= recommended.use_openrouter;
        self.use_nvidia |= recommended.use_nvidia;
        self.use_ollama |= recommended.use_ollama;
    }

    fn apply_changed_builtin_preset_models(
        &mut self,
        previous_models: &PresetModelDefaults,
    ) -> usize {
        self.sync_active_profile_from_presets();
        let current_models = builtin_preset_model_defaults();
        let changes = changed_model_slots(previous_models, &current_models);
        let mut updated = 0;

        for profile in &mut self.preset_profiles {
            for preset in &mut profile.presets {
                let Some(preset_changes) = changes.get(&preset.id) else {
                    continue;
                };
                for change in preset_changes {
                    let Some(block) = preset.blocks.get_mut(change.block_index) else {
                        continue;
                    };
                    if block.block_type == change.block_type && block.model != change.current_model
                    {
                        block.model = change.current_model.clone();
                        updated += 1;
                    }
                }
            }
        }

        self.ensure_preset_profiles();
        updated
    }

    fn synthesize_legacy_recommendation_update(
        &self,
        current_version: &str,
        current_baseline: &RecommendationBaseline,
    ) -> Option<PendingPresetModelUpdate> {
        let mut observed_models = current_baseline.models.clone();
        let all_saved_presets = self.presets.iter().chain(
            self.preset_profiles
                .iter()
                .flat_map(|profile| profile.presets.iter()),
        );
        for preset in all_saved_presets {
            let Some(slots) = observed_models.get_mut(&preset.id) else {
                continue;
            };
            let Some(current_slots) = current_baseline.models.get(&preset.id) else {
                continue;
            };
            for (idx, block) in preset.blocks.iter().enumerate() {
                let Some((current_type, current_model)) = current_slots.get(idx) else {
                    continue;
                };
                if block.block_type == *current_type
                    && block.model != *current_model
                    && !self.is_user_custom_model(&block.model)
                {
                    slots[idx].1 = block.model.clone();
                }
            }
        }

        let models_differ =
            !changed_model_slots(&observed_models, &current_baseline.models).is_empty();
        let chains_differ = self.model_priority_chains.image_to_text
            != current_baseline.model_priority_chains.image_to_text
            || self.model_priority_chains.text_to_text
                != current_baseline.model_priority_chains.text_to_text;
        let providers_missing =
            missing_recommended_provider(self, &current_baseline.recommended_provider_defaults);

        if !models_differ && !chains_differ && !providers_missing {
            return None;
        }

        Some(PendingPresetModelUpdate {
            target_version: current_version.to_string(),
            previous_models: observed_models,
            previous_model_priority_chains: chains_differ
                .then(|| self.model_priority_chains.clone()),
            previous_recommended_provider_defaults: providers_missing.then_some(
                RecommendedProviderDefaults {
                    use_groq: self.use_groq,
                    use_gemini: self.use_gemini,
                    use_openrouter: self.use_openrouter,
                    use_nvidia: self.use_nvidia,
                    use_ollama: self.use_ollama,
                },
            ),
        })
    }

    fn is_user_custom_model(&self, model_id: &str) -> bool {
        if model_id.is_empty() {
            return false;
        }
        model_id.starts_with("ollama-")
            || model_id == self.ollama_vision_model
            || model_id == self.ollama_text_model
            || self.custom_models.iter().any(|model| model.id == model_id)
    }
}

fn pending_has_recommendation_changes(
    pending: &PendingPresetModelUpdate,
    current: &RecommendationBaseline,
) -> bool {
    let preset_models_changed =
        !changed_model_slots(&pending.previous_models, &current.models).is_empty();
    let priority_chains_changed = pending
        .previous_model_priority_chains
        .as_ref()
        .is_some_and(|previous| previous != &current.model_priority_chains);
    let provider_defaults_changed = pending
        .previous_recommended_provider_defaults
        .as_ref()
        .is_some_and(|previous| previous != &current.recommended_provider_defaults);
    preset_models_changed || priority_chains_changed || provider_defaults_changed
}

fn missing_recommended_provider(
    config: &Config,
    recommended: &RecommendedProviderDefaults,
) -> bool {
    (recommended.use_groq && !config.use_groq)
        || (recommended.use_gemini && !config.use_gemini)
        || (recommended.use_openrouter && !config.use_openrouter)
        || (recommended.use_nvidia && !config.use_nvidia)
        || (recommended.use_ollama && !config.use_ollama)
}

#[derive(Debug, PartialEq, Eq)]
struct ModelChange {
    block_index: usize,
    block_type: String,
    current_model: String,
}

fn changed_model_slots(
    previous: &PresetModelDefaults,
    current: &PresetModelDefaults,
) -> std::collections::BTreeMap<String, Vec<ModelChange>> {
    let mut changes = std::collections::BTreeMap::new();

    for (preset_id, previous_blocks) in previous {
        let Some(current_blocks) = current.get(preset_id) else {
            continue;
        };
        let preset_changes = previous_blocks
            .iter()
            .zip(current_blocks)
            .enumerate()
            .filter_map(
                |(
                    block_index,
                    ((previous_type, previous_model), (current_type, current_model)),
                )| {
                    if previous_type != current_type || previous_model == current_model {
                        return None;
                    }
                    Some(ModelChange {
                        block_index,
                        block_type: previous_type.clone(),
                        current_model: current_model.clone(),
                    })
                },
            )
            .collect::<Vec<_>>();
        if !preset_changes.is_empty() {
            changes.insert(preset_id.clone(), preset_changes);
        }
    }

    changes
}

fn restore_preset_user_state(presets: &mut [Preset], previous_presets: &[Preset]) {
    for preset in presets {
        let Some(previous) = previous_presets
            .iter()
            .find(|previous| previous.id == preset.id)
        else {
            continue;
        };
        preset.hotkeys = previous.hotkeys.clone();
        preset.is_favorite = previous.is_favorite;
    }
}

fn builtin_preset_model_defaults() -> PresetModelDefaults {
    preset_model_defaults(&get_default_presets())
}

fn preset_model_defaults(presets: &[Preset]) -> PresetModelDefaults {
    presets
        .iter()
        .filter(|preset| preset.is_builtin())
        .map(|preset| {
            (
                preset.id.clone(),
                preset
                    .blocks
                    .iter()
                    .map(|block| (block.block_type.clone(), block.model.clone()))
                    .collect(),
            )
        })
        .collect()
}

#[cfg(all(test, not(feature = "recorder-worker")))]
#[path = "preset_defaults_tests.rs"]
mod tests;
