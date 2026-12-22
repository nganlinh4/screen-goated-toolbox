//! Sends prompt and text pairs from a file through the app's text request.
//!
//! For comparing prompt wording or request changes on many models at once. The
//! file is a JSON list of `{ "id", "instruction", "text" }`; answers are written as
//! JSON lines and never enter catalog history.

use std::io::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use super::answer_cap::AnswerCap;
use super::setup::{Credentials, Pacer};
use crate::api::{TranslateTextRequest, translate_text_streaming};
use crate::model_config::ModelType;

#[derive(Deserialize)]
struct Pair {
    id: String,
    instruction: String,
    text: String,
    /// Sends the pair as a JSON request, whose text the app does not mark.
    #[serde(default)]
    expects_json: bool,
}

fn path(name: &str) -> Result<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .with_context(|| format!("set {name}"))
}

pub(super) fn run() -> Result<()> {
    let input = path("CATALOG_BENCH_TEXT_PROBE_INPUT")?;
    let pairs: Vec<Pair> = serde_json::from_slice(&std::fs::read(&input)?)
        .with_context(|| format!("read {}", input.display()))?;
    let mut output = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path("CATALOG_BENCH_TEXT_PROBE_OUTPUT")?)?;
    super::runner::refresh_production_model_feed(&Credentials::load()?);
    let credentials = Credentials::load()?;
    let models = super::setup::select_models(
        ModelType::Text,
        super::setup::model_filter().as_ref(),
        super::setup::provider_filter().as_ref(),
        &credentials,
    );
    ensure!(!models.is_empty(), "no text model selected");
    if models.iter().any(|model| model.provider == "gemini-live") {
        crate::api::gemini_live::init_gemini_live();
    }
    let mut pacer = Pacer::from_env(&credentials)?;
    for pair in &pairs {
        for model in &models {
            pacer.wait(model);
            let mut cap = AnswerCap::start();
            let started = Instant::now();
            let result = credentials.with_provider_key(&model.provider, |provider_key| {
                translate_text_streaming(
                    TranslateTextRequest {
                        max_output_tokens: None,
                        search_enabled: false,
                        search_capability: None,
                        search_tool_enabled_by_default: None,
                        groq_api_key: Credentials::groq_key_for(&model.provider, provider_key),
                        gemini_api_key: provider_key,
                        text: pair.text.clone(),
                        instruction: pair.instruction.clone(),
                        model: model.full_name.clone(),
                        provider: model.provider.clone(),
                        streaming_enabled: true,
                        use_json_format: pair.expects_json,
                        response_schema: None,
                        search_label: None,
                        ui_language: "en",
                        cancel_token: cap.cancel_token(),
                        request_timeout: None,
                        target_language: None,
                    },
                    |chunk| cap.text.push_str(chunk),
                )
            });
            let milliseconds = started.elapsed().as_millis() as u64;
            let (answer, error) = match result {
                Ok(answer) => (Some(answer), None),
                Err(error) => (None, Some(cap.describe(&error))),
            };
            let row = serde_json::json!({
                "id": pair.id, "model_id": model.id, "ms": milliseconds,
                "answer": answer, "error": error,
            });
            writeln!(output, "{row}")?;
        }
    }
    Ok(())
}
