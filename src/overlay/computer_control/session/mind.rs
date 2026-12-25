//! Shared Gemini vision+thinking worker consultation for the Action Core,
//! multi-view gather plans, and independent screen review. Only the winning
//! answer is returned. Workers never perform desktop actions directly.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::model_config::{
    CONTROL_STUCK_MODEL_CHAIN_IDS, CONTROL_THINKING_MODEL_CHAIN_IDS,
    CONTROL_WORKING_MODEL_CHAIN_IDS,
};
use crate::overlay::computer_control::diary;
use crate::overlay::computer_control::race::{
    Ask, Cancel, Patience, Question, ask_model, compete_with_backup,
};

/// Who is asked, in turn, and how long each may think.
#[derive(Clone, Copy)]
pub(super) struct Thinkers {
    models: &'static [&'static str],
    backup: &'static [&'static str],
    level: &'static str,
    patience: Patience,
}

/// Give the preferred worker about one typical vision round before racing
/// a high-capacity model. All attempts share one deadline.
pub(super) const fn preferred(level: &'static str) -> Thinkers {
    Thinkers {
        models: CONTROL_STUCK_MODEL_CHAIN_IDS,
        backup: CONTROL_THINKING_MODEL_CHAIN_IDS,
        level,
        patience: Patience {
            head_start: Duration::from_secs(4),
            longest: Duration::from_secs(40),
        },
    }
}

/// High-quota, fast thinking+vision workers for interactive Action Core rounds,
/// racing the heavier chain only if the fast pair stalls or is unavailable.
pub(super) const fn interactive(level: &'static str) -> Thinkers {
    Thinkers {
        models: CONTROL_WORKING_MODEL_CHAIN_IDS,
        backup: CONTROL_STUCK_MODEL_CHAIN_IDS,
        level,
        patience: Patience {
            // One answer takes 2 to 7 seconds, nearly all of it thinking. A
            // second model that starts early often wins against a slow run.
            head_start: Duration::from_millis(2_500),
            longest: Duration::from_secs(30),
        },
    }
}

/// Independent screen review has its own worker order.
pub(super) const STEADY: Thinkers = Thinkers {
    models: CONTROL_WORKING_MODEL_CHAIN_IDS,
    backup: &[],
    level: "MEDIUM",
    patience: Patience {
        head_start: Duration::from_secs(9),
        longest: Duration::from_secs(40),
    },
};

pub(super) fn consult(
    parts: Value,
    thinkers: Thinkers,
    schema: Option<Value>,
    cancel: &Cancel,
) -> Result<String> {
    let ask: Arc<Ask> = Arc::new(move |model_id, cancel, on_answer| {
        let question = Question {
            parts: &parts,
            thinking_level: Some(thinkers.level),
            schema: schema.as_ref(),
            longest: thinkers.patience.longest,
            label: "thinking",
        };
        // Half an answer is of no use here, so it counts only when complete.
        let answer = ask_model(model_id, &question, cancel, &mut |_| {})?;
        ensure!(!answer.trim().is_empty(), "empty reasoning result");
        if schema.is_some() {
            ensure!(
                serde_json::from_str::<Value>(&answer)?.is_object(),
                "expected a structured result"
            );
        }
        diary::note("thought", || format!("{model_id}: {answer}"));
        on_answer(answer.trim());
        Ok(())
    });
    let mut answer = String::new();
    compete_with_backup(
        thinkers.models,
        thinkers.backup,
        thinkers.patience,
        cancel,
        ask,
        |_, text| {
            answer = text.to_string();
        },
    )?;
    Ok(answer)
}

fn picture_part(jpeg: &[u8]) -> Value {
    json!({ "inlineData": { "mimeType": "image/jpeg", "data": STANDARD.encode(jpeg) }})
}

/// Crisp high-resolution image for fast interactive Action Core rounds.
pub(super) fn high_picture_part(jpeg: &[u8]) -> Value {
    let mut part = picture_part(jpeg);
    part["mediaResolution"] = json!({ "level": "MEDIA_RESOLUTION_HIGH" });
    part
}

/// Every letter in it can be read, at twice the price.
pub(super) fn sharp_picture_part(jpeg: &[u8]) -> Value {
    let mut part = picture_part(jpeg);
    part["mediaResolution"] = json!({ "level": "MEDIA_RESOLUTION_ULTRA_HIGH" });
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_thinker_can_see() {
        let thinkers = [preferred("HIGH"), interactive("MEDIUM"), STEADY];
        for id in thinkers
            .iter()
            .flat_map(|group| group.models.iter().chain(group.backup))
        {
            let model = crate::model_config::get_model_by_id(id).unwrap();
            assert_eq!(model.provider, "google", "{id}");
            assert_eq!(
                model.model_type,
                crate::model_config::ModelType::Vision,
                "{id}"
            );
        }
    }
}
