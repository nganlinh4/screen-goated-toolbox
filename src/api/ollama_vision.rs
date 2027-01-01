//! Image-and-text generation with an Ollama vision model. Only the host app
//! sends images; the recorder worker generates text alone.

use super::{ensure_active, generate_agent, read_generate_response};
use anyhow::{Result, anyhow};
use std::sync::atomic::AtomicBool;

/// Generate with Ollama vision model (image + text)
pub struct OllamaVisionRequest<'a> {
    pub base_url: &'a str,
    pub model: &'a str,
    pub prompt: &'a str,
    /// A PNG file.
    pub image_base64: &'a str,
    pub streaming_enabled: bool,
    pub ui_language: &'a str,
    pub cancel_token: Option<&'a AtomicBool>,
}

pub fn ollama_generate_vision<F>(
    request: OllamaVisionRequest<'_>,
    mut on_chunk: F,
) -> Result<String>
where
    F: FnMut(&str),
{
    ollama_generate_vision_dyn(request, &mut on_chunk)
}

#[inline(never)]
fn ollama_generate_vision_dyn(
    request: OllamaVisionRequest<'_>,
    on_chunk: &mut dyn FnMut(&str),
) -> Result<String> {
    let OllamaVisionRequest {
        base_url,
        model,
        prompt,
        image_base64,
        streaming_enabled,
        ui_language,
        cancel_token,
    } = request;
    ensure_active(cancel_token)?;
    let url = format!("{}/api/generate", base_url.trim_end_matches('/'));

    let payload = serde_json::json!({
        "model": model,
        "prompt": prompt,
        "images": [image_base64],
        "stream": streaming_enabled
    });

    let resp = generate_agent(streaming_enabled)
        .post(&url)
        .send_json(&payload)
        .map_err(|e| anyhow!("Ollama Vision API Error: {}", e))?;
    ensure_active(cancel_token)?;

    read_generate_response(resp, streaming_enabled, ui_language, cancel_token, on_chunk)
}
