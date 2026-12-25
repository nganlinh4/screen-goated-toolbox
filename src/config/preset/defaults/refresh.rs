//! Settings hold a full copy of every built-in, so a better prompt would only
//! ever reach new installations. A prompt that is still word for word one that
//! was released is not the user's own, and follows the current one.

use sha2::{Digest as _, Sha256};

use super::super::Preset;
use super::CATALOG;

pub(super) fn fingerprint(prompt: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(prompt.as_bytes()));
    digest[..16].to_string()
}

pub(in crate::config) fn is_released(prompt: &str) -> bool {
    CATALOG.shipped_prompts.contains(&fingerprint(prompt))
}

/// Gives the steps of a saved built-in the current prompts, except where the
/// user changed the prompt or the steps.
pub(in crate::config) fn refresh_prompts(preset: &mut Preset) {
    let built_in = CATALOG.presets.iter().find(|it| it.id == preset.id);
    let Some(built_in) = built_in.filter(|it| it.steps.len() == preset.blocks.len()) else {
        return;
    };
    for (block, step) in preset.blocks.iter_mut().zip(&built_in.steps) {
        let current = CATALOG.prompt(step);
        if block.block_type != step.kind.block_type() || block.prompt == current {
            continue;
        }
        // Presets that ask first were released without a prompt of their own.
        let was_released = if block.prompt.is_empty() {
            built_in.ask_first
        } else {
            is_released(&block.prompt)
        };
        if was_released {
            block.prompt = current;
        }
    }
}
