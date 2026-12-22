//! Checks which models really search with these credentials.
//!
//! A free plan may refuse the tool on an endpoint that documents it, which ordinary
//! benchmark calls never notice because they omit it. Only a model that answers here
//! carries `supports_search`. Models named in the filter are tried without the flag,
//! so a new or withdrawn one can earn it.

use std::time::Instant;

use anyhow::{Context, Result, ensure};

use super::answer_cap::AnswerCap;
use super::setup::{Credentials, Pacer};
use crate::api::{TranslateTextRequest, translate_text_streaming};
use crate::model_config::{ModelType, model_supports_text_search};

const PRESET_ID: &str = "preset_internet_search";
const QUERIES: [&str; 3] = [
    "latest stable Rust release version and its release date",
    "current holder of the men's marathon world record and the time",
    "thời tiết Hà Nội hôm nay",
];

pub(super) fn run() -> Result<()> {
    let credentials = Credentials::load()?;
    let named = super::setup::model_filter();
    let models = super::setup::select_models(
        ModelType::Text,
        named.as_ref(),
        super::setup::provider_filter().as_ref(),
        &credentials,
    )
    .into_iter()
    .filter(|model| named.is_some() || model_supports_text_search(model))
    .collect::<Vec<_>>();
    ensure!(!models.is_empty(), "no selected model supports search");
    let block = crate::config::preset::defaults::create_text_presets()
        .into_iter()
        .find(|preset| preset.id == PRESET_ID)
        .and_then(|preset| preset.blocks.into_iter().find(|block| block.search_enabled))
        .context("the internet search preset has a search block")?;
    let mut pacer = Pacer::from_env(&credentials)?;
    for query in QUERIES {
        for model in &models {
            pacer.wait(model);
            let mut cap = AnswerCap::start();
            let started = Instant::now();
            let result = credentials.with_provider_key(&model.provider, |provider_key| {
                translate_text_streaming(
                    TranslateTextRequest {
                        max_output_tokens: None,
                        search_enabled: true,
                        search_capability: Some(true),
                        search_tool_enabled_by_default: None,
                        groq_api_key: Credentials::groq_key_for(&model.provider, provider_key),
                        gemini_api_key: provider_key,
                        text: query.to_string(),
                        instruction: block.prompt.clone(),
                        model: model.full_name.clone(),
                        provider: model.provider.clone(),
                        streaming_enabled: true,
                        use_json_format: false,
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
            let seconds = started.elapsed().as_secs_f64();
            let (status, text) = match result {
                Ok(answer) => ("success", answer),
                Err(error) => ("error", cap.describe(&error)),
            };
            println!(
                "BENCH_SEARCH model={} status={status} seconds={seconds:.1} query={query:?}\n{text}\n",
                model.id
            );
        }
    }
    Ok(())
}
