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
use crate::race::{Ask, Patience, Question, ask_model, compete_with_backup};
use crate::types::{ModelCatalog, ModelSpec};

#[derive(Clone, Copy)]
pub(crate) enum Chain {
    Preferred,
    Interactive,
    Steady,
}

#[derive(Clone, Copy)]
pub(crate) struct Thinkers {
    pub chain: Chain,
    pub level: &'static str,
    pub patience: Patience,
}

/// Give the preferred worker about one typical vision round before racing
/// a high-capacity model. All attempts share one deadline.
pub(crate) const fn preferred(level: &'static str) -> Thinkers {
    Thinkers {
        chain: Chain::Preferred,
        level,
        patience: Patience {
            head_start: Duration::from_secs(4),
            longest: Duration::from_secs(40),
        },
    }
}

/// High-quota, fast thinking+vision workers for interactive Action Core rounds,
/// racing the heavier chain only if the fast pair stalls or is unavailable.
pub(crate) const fn interactive(level: &'static str) -> Thinkers {
    Thinkers {
        chain: Chain::Interactive,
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
pub(crate) const STEADY: Thinkers = Thinkers {
    chain: Chain::Steady,
    level: "MEDIUM",
    patience: Patience {
        head_start: Duration::from_secs(9),
        longest: Duration::from_secs(40),
    },
};

fn chain_specs(catalog: &ModelCatalog, chain: Chain) -> (Vec<ModelSpec>, Vec<ModelSpec>) {
    match chain {
        Chain::Preferred => (catalog.stuck.clone(), catalog.thinking.clone()),
        Chain::Interactive => (catalog.working.clone(), catalog.stuck.clone()),
        Chain::Steady => (catalog.working.clone(), Vec::new()),
    }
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
    let (primary, backup) = chain_specs(runtime.catalog(), thinkers.chain);
    let primary_ids: Vec<String> = primary.iter().map(|s| s.id.clone()).collect();
    let backup_ids: Vec<String> = backup.iter().map(|s| s.id.clone()).collect();
    let primary_refs: Vec<&str> = primary_ids.iter().map(String::as_str).collect();
    let backup_refs: Vec<&str> = backup_ids.iter().map(String::as_str).collect();
    let specs: Vec<ModelSpec> = primary.into_iter().chain(backup).collect();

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
    compete_with_backup(
        runtime.as_ref(),
        &primary_refs,
        &backup_refs,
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
