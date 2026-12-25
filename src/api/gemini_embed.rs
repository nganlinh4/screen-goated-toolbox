//! Gemini Embedding 2 client: one text to one vector (`embedContent`).

use crate::api::client::{UREQ_AGENT, with_request_timeout};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::time::Duration;

pub(crate) fn embed_text(
    text: &str,
    api_key: &str,
    dimensions: usize,
    timeout: Duration,
) -> Result<Vec<f32>> {
    let model = crate::model_config::GEMINI_EMBEDDING_API_MODEL;
    let url =
        format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:embedContent");
    let values = try_embed(
        &url,
        api_key,
        &json!({
            "content": { "parts": [{ "text": text }] },
            "outputDimensionality": dimensions,
        }),
        Some(timeout),
    )?;
    anyhow::ensure!(
        values.len() == dimensions
            && values.iter().all(|value| value.is_finite())
            && values.iter().any(|value| *value != 0.0),
        "invalid text embedding"
    );
    Ok(values)
}

fn try_embed(
    url: &str,
    api_key: &str,
    payload: &Value,
    timeout: Option<Duration>,
) -> Result<Vec<f32>> {
    let request = UREQ_AGENT.post(url).header("x-goog-api-key", api_key);
    let resp = with_request_timeout(request, timeout)
        .send_json(payload)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let root: Value = resp
        .into_body()
        .read_json()
        .context("parse embed response")?;
    // Embedding 2: { "embeddings": [ { "values": [...] } ] }
    // Single (001): { "embedding": { "values": [...] } } — accept both.
    let values = root
        .get("embeddings")
        .and_then(|e| e.get(0))
        .and_then(|e| e.get("values"))
        .or_else(|| root.get("embedding").and_then(|e| e.get("values")))
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("no embedding values in response"))?;
    Ok(values
        .iter()
        .filter_map(|v| v.as_f64().map(|f| f as f32))
        .collect())
}
