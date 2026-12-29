//! Vision+thinking worker chains routed through `HostRuntime::catalog()` and
//! `HostTransport`. Workers only return structured reasoning; they never act.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::diary;
use crate::host::{Cancel, HostRuntime, HostTransport};
use crate::race::{Ask, Patience, Question, ask_model, compete};
use crate::types::{ModelCatalog, ModelSpec};

#[derive(Clone, Copy)]
pub(crate) enum Chain {
    Interactive,
    Steady,
}

#[derive(Clone, Copy)]
pub(crate) struct Thinkers {
    pub chain: Chain,
    pub level: &'static str,
    pub patience: Patience,
}

const MAX_WORKERS: usize = 2;

/// Give a normal vision round time to finish. An error advances immediately.
pub(crate) const fn interactive(level: &'static str) -> Thinkers {
    Thinkers {
        chain: Chain::Interactive,
        level,
        patience: Patience {
            head_start: Duration::from_secs(7),
            longest: Duration::from_secs(30),
        },
    }
}

/// Independent screen review has its own worker order.
pub(crate) const STEADY: Thinkers = Thinkers {
    chain: Chain::Steady,
    level: "MEDIUM",
    patience: Patience {
        head_start: Duration::from_secs(9),
        longest: Duration::from_secs(40),
    },
};

fn available_workers(
    catalog: &ModelCatalog,
    chain: Chain,
    resting: impl Fn(&str) -> bool,
) -> Vec<ModelSpec> {
    let mut workers = Vec::new();
    for group in [&catalog.working, &catalog.stuck, &catalog.thinking] {
        for spec in group {
            if resting(&spec.id)
                || workers
                    .iter()
                    .any(|w: &ModelSpec| w.id == spec.id || w.api_name == spec.api_name)
            {
                continue;
            }
            workers.push(spec.clone());
            if workers.len() == MAX_WORKERS {
                break;
            }
        }
        // A single available working model doesn't need a speculative expensive backup.
        if !workers.is_empty() || matches!(chain, Chain::Steady) {
            break;
        }
    }
    workers
}

pub(crate) fn consult(
    transport: &Arc<dyn HostTransport>,
    runtime: &Arc<dyn HostRuntime>,
    parts: Value,
    thinkers: Thinkers,
    schema: Option<Value>,
    cancel: &Cancel,
) -> Result<String> {
    let api_key = runtime
        .api_key("google")
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| anyhow!("NO_API_KEY:google"))?;
    let specs = available_workers(runtime.catalog(), thinkers.chain, |id| {
        runtime.is_model_resting(id)
    });
    ensure!(!specs.is_empty(), "no available reasoning worker");
    let ids: Vec<_> = specs.iter().map(|s| s.id.clone()).collect();
    let workers: Vec<_> = ids.iter().map(String::as_str).collect();

    let runtime_for_ask = Arc::clone(runtime);
    let transport = Arc::clone(transport);
    let ask: Arc<Ask> = Arc::new(move |model_id, cancel, on_answer| {
        let api_model = specs
            .iter()
            .find(|s| s.id == model_id)
            .map(|s| s.api_name.as_str())
            .unwrap_or(model_id);
        let question = Question {
            parts: &parts,
            thinking_level: Some(thinkers.level),
            schema: schema.as_ref(),
            media_resolution: None,
            enable_google_search: false,
            longest: thinkers.patience.longest,
            label: "thinking",
        };
        let answer = ask_model(
            &transport,
            runtime_for_ask.as_ref(),
            &api_key,
            (model_id, api_model),
            &question,
            cancel,
            &mut |_| {},
        )?;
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
    compete(
        runtime.as_ref(),
        &workers,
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
    json!({ "inlineData": { "mimeType": "image/jpeg", "data": STANDARD.encode(jpeg) } })
}

/// High-resolution image part for interactive Action Core rounds.
pub(crate) fn high_picture_part(jpeg: &[u8]) -> Value {
    let mut part = picture_part(jpeg);
    part["mediaResolution"] = json!({ "level": "MEDIA_RESOLUTION_HIGH" });
    part
}

/// Ultra-high-resolution image part for escalated rounds, crops, and audits.
pub(crate) fn sharp_picture_part(jpeg: &[u8]) -> Value {
    let mut part = picture_part(jpeg);
    part["mediaResolution"] = json!({ "level": "MEDIA_RESOLUTION_ULTRA_HIGH" });
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_preserves_order_skips_cooldowns_and_limits_distinct_workers() {
        let worker = |id: &str, api: &str| ModelSpec {
            id: id.into(),
            api_name: api.into(),
            provider: "google".into(),
        };
        let catalog = ModelCatalog {
            working: vec![
                worker("a", "1"),
                worker("alias", "1"),
                worker("b", "2"),
                worker("c", "3"),
            ],
            stuck: vec![worker("d", "4")],
            ..Default::default()
        };
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../parity-fixtures/phone-control/model-chain.json"
        ))
        .unwrap();
        assert_eq!(
            fixture["action_core"]["max_workers_per_consultation"],
            MAX_WORKERS
        );
        for level in ["LOW", "MEDIUM"] {
            let picked = available_workers(&catalog, interactive(level).chain, |_| false);
            assert_eq!(
                picked,
                [catalog.working[0].clone(), catalog.working[2].clone()]
            );
        }
        let only = available_workers(&catalog, Chain::Interactive, |id| id != "b" && id != "d");
        assert_eq!(only, [catalog.working[2].clone()]);
        let fallback = available_workers(&catalog, Chain::Interactive, |id| id != "d");
        assert_eq!(fallback, catalog.stuck);
        assert!(available_workers(&catalog, STEADY.chain, |id| id != "d").is_empty());
        assert!(available_workers(&catalog, Chain::Interactive, |_| true).is_empty());
    }
}
