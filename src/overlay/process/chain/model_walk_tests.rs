use super::*;
use crate::config::types::CustomModelDefinition;
use crate::retry_model_chain::{PresetRetryOrder, RetryChainKind};
use crate::user_failure::FailureKind;

const SILENT: &str = "Gemini API: timeout: receive body";

/// Local models only, so no saved or environment key can change the order.
fn config(ids: &[&str]) -> Config {
    let mut config = Config {
        use_groq: false,
        use_gemini: false,
        use_openrouter: false,
        use_nvidia: false,
        use_ollama: true,
        custom_models: ids
            .iter()
            .map(|id| CustomModelDefinition {
                id: (*id).into(),
                provider: "ollama".into(),
                full_name: format!("api-{id}"),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    config.adaptive_model_priority.text_to_text = false;
    // The chain would otherwise go on to a built-in model that needs no key.
    config
        .adaptive_model_priority
        .text_to_text_overrides
        .excluded = crate::model_config::get_all_models()
        .iter()
        .map(|model| model.id.clone())
        .collect();
    config.model_priority_chains.text_to_text = ids.iter().map(|id| (*id).into()).collect();
    config
}

fn model(id: &str) -> WalkModel {
    WalkModel {
        id: id.into(),
        full_name: format!("api-{id}"),
        provider: "ollama".into(),
    }
}

struct Walked {
    asked: Vec<String>,
    notices: Vec<(String, String)>,
    last: WalkModel,
    answer: Result<String, StepFailure>,
}

fn walk(ids: &[&str], with_order: bool, answers: &[Result<&str, &str>]) -> Walked {
    let config = config(ids);
    let order = PresetRetryOrder::new(RetryChainKind::TextToText, ids[0], &config);
    let (mut asked, mut notices) = (Vec::new(), Vec::new());
    let (last, answer) = ModelWalk {
        first: model(ids[0]),
        chosen_id: ids[0],
        order: with_order.then_some(&order as &dyn RetryOrder),
        search_enabled: false,
        config: &config,
    }
    .run(
        |error| error.to_string() == "Cancelled",
        |step| notices.push((step.from.id.clone(), step.to.id.clone())),
        |model| {
            asked.push(model.id.clone());
            answers[asked.len() - 1]
                .map(str::to_string)
                .map_err(|error| anyhow::anyhow!(error.to_string()))
        },
    );
    Walked {
        asked,
        notices,
        last,
        answer,
    }
}

#[test]
fn a_silent_or_blank_model_hands_over_to_the_next() {
    let ids = ["walk-silent", "walk-blank", "walk-answers"];
    let walked = walk(&ids, true, &[Err(SILENT), Ok(" \n"), Ok("answer")]);
    assert_eq!(walked.asked, ids);
    assert_eq!(walked.answer.unwrap(), "answer");
    assert_eq!(walked.last, model("walk-answers"));
    assert_eq!(
        walked.notices,
        [
            ("walk-silent".into(), "walk-blank".into()),
            ("walk-blank".into(), "walk-answers".into())
        ]
    );
}

#[test]
fn a_model_on_cooldown_is_passed_over_without_a_request() {
    let ids = ["walk-cooling", "walk-warm"];
    let first = walk(&ids, true, &[Err(SILENT), Ok("one")]);
    assert_eq!(first.asked, ids);
    let second = walk(&ids, true, &[Ok("two")]);
    assert_eq!(second.asked, ["walk-warm"]);
    assert_eq!(second.answer.unwrap(), "two");
}

#[test]
fn a_final_error_or_a_missing_order_ends_the_walk() {
    let cancelled = walk(
        &["walk-cancelled", "walk-unasked"],
        true,
        &[Err("Cancelled")],
    );
    assert_eq!(cancelled.asked, ["walk-cancelled"]);
    assert!(cancelled.answer.is_err() && cancelled.notices.is_empty());

    let single = walk(&["walk-single", "walk-other"], false, &[Err(SILENT)]);
    assert_eq!(single.asked, ["walk-single"]);
    assert!(single.answer.is_err() && single.notices.is_empty());
}

#[test]
fn a_walk_without_any_answer_reports_the_chosen_models_cause() {
    let ids = ["walk-chosen", "walk-last"];
    let walked = walk(&ids, true, &[Err(SILENT), Err("Ollama API HTTP 503: busy")]);
    assert_eq!(walked.asked, ids);
    assert_eq!(walked.last, model("walk-last"));
    let StepFailure { failure, error } = walked.answer.unwrap_err();
    assert_eq!(failure.kind, FailureKind::Timeout);
    assert_eq!(error.to_string(), "Ollama API HTTP 503: busy");
}
