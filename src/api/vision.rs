use super::client::provider_connection::finish_stream;
use super::client::{UREQ_AGENT, record_groq_json_usage, record_usage_headers};
use super::gemini_generate::{GeminiGenerateRequest, stream_gemini_generate};
use super::openai_compat::stream_openai_compat_payload;
use crate::api::providers::Provider;
use anyhow::Result;
use image::{ImageBuffer, Rgba};
use std::io::BufReader;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Instant;

mod image_payload;
mod payloads;
mod repetition;
mod request_policy;
mod telemetry;
use image_payload::{GROQ_SAFE_REQUEST_BYTES, prepare_image_payload};
use payloads::{groq_vision_payload, nvidia_vision_payload, openrouter_vision_payload};

/// A QR scan that read the image but found no code: an outcome to tell the
/// user plainly, not a provider failure.
#[derive(Debug)]
pub struct QrNotFound(String);

impl std::fmt::Display for QrNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "QR_NOT_FOUND: {}", self.0)
    }
}

impl std::error::Error for QrNotFound {}

pub struct TranslateImageRequest<'a> {
    pub groq_api_key: &'a str,
    pub gemini_api_key: &'a str,
    pub prompt: String,
    pub model: String,
    pub provider: String,
    pub image: ImageBuffer<Rgba<u8>, Vec<u8>>,
    pub original_bytes: Option<Arc<[u8]>>,
    pub streaming_enabled: bool,
    /// Optional structured-output contract. Each provider applies it only when
    /// the selected model documents support for constrained JSON.
    pub response_schema: Option<serde_json::Value>,
    pub cancel_token: Option<Arc<AtomicBool>>,
    pub request_timeout: Option<crate::api::client::RequestTimeouts>,
}

pub fn translate_image_streaming<F>(
    request: TranslateImageRequest<'_>,
    mut on_chunk: F,
) -> Result<String>
where
    F: FnMut(&str),
{
    translate_image_streaming_dyn(request, &mut on_chunk)
}

#[inline(never)]
fn translate_image_streaming_dyn(
    request: TranslateImageRequest<'_>,
    on_chunk: &mut dyn FnMut(&str),
) -> Result<String> {
    let mut trace = telemetry::VisionCallTrace::start(&request);
    let mut output_observer = trace.output_observer();
    // Applied only to endpoints the catalog records as restating their output.
    //
    // The salvage edits a reply, and every edit is a chance to remove correct
    // text. Running it against an endpoint that does not have the fault buys
    // nothing and risks exactly that, so the scope follows the measurement: one
    // endpoint has been shown to do this, in a matrix where the alternative was
    // clean on the same images, and the flag lives beside it in the catalog.
    let salvage_restatements =
        crate::model_config::vision_request_profile(&request.provider, &request.model)
            .restates_output;
    let mut normalizer = crate::api::output_normalization::OutputNormalizer::default();
    let mut guard = repetition::RepetitionGuard::default();
    let result = {
        let mut observed_chunk = |chunk: &str| {
            output_observer.observe(chunk);
            let Some(text) = normalizer.observe(chunk) else {
                return;
            };
            if !salvage_restatements {
                on_chunk(&text);
            } else if let Some(replacement) = text.strip_prefix(crate::api::WIPE_SIGNAL) {
                guard.restart(replacement);
                on_chunk(&text);
            } else {
                match guard.observe(&text) {
                    repetition::GuardAction::Paint => on_chunk(&text),
                    repetition::GuardAction::Replace(text) => {
                        on_chunk(&format!("{}{text}", crate::api::WIPE_SIGNAL));
                    }
                    repetition::GuardAction::Suppress => {}
                }
            }
        };
        translate_image_streaming_inner(request, &mut trace, &mut observed_chunk)
    };
    let result = result
        .map(|content| normalizer.finish(content))
        .map(|content| {
            if salvage_restatements {
                guard.finish(content)
            } else {
                content
            }
        })
        .and_then(|content| {
            anyhow::ensure!(
                !content.trim().is_empty(),
                "PROVIDER_RESPONSE_INVALID:Provider returned no output content"
            );
            Ok(content)
        });
    trace.finish(&result, &output_observer);
    result
}

#[inline(never)]
fn translate_image_streaming_inner(
    request: TranslateImageRequest<'_>,
    trace: &mut telemetry::VisionCallTrace,
    on_chunk: &mut dyn FnMut(&str),
) -> Result<String> {
    let TranslateImageRequest {
        groq_api_key,
        gemini_api_key,
        prompt,
        model,
        provider,
        image,
        original_bytes,
        streaming_enabled,
        response_schema,
        cancel_token,
        request_timeout,
    } = request;

    if Provider::from_wire(&provider) == Some(Provider::Local) {
        // The reader takes the whole picture: nothing is made smaller to be sent.
        trace.mark_provider_started();
        let cancelled = cancel_token.unwrap_or_default();
        let text = crate::overlay::screen_translate::read_text(&image, &cancelled)?;
        on_chunk(&text);
        return Ok(text);
    }

    let saved_openrouter_key = crate::APP
        .lock()
        .ok()
        .map(|app| app.config.openrouter_api_key.clone())
        .unwrap_or_default();
    let openrouter_api_key =
        super::provider_credentials::resolve("OPENROUTER_API_KEY", &saved_openrouter_key);

    let saved_nvidia_key = crate::APP
        .lock()
        .ok()
        .map(|app| app.config.nvidia_api_key.clone())
        .unwrap_or_default();
    let nvidia_api_key = super::provider_credentials::resolve("NVIDIA_API_KEY", &saved_nvidia_key);

    let prepare_started = Instant::now();
    let prepared_image = prepare_image_payload(
        provider.as_str(),
        &model,
        image,
        original_bytes,
        prompt.len(),
    )?;
    trace.record_prepared(
        prepared_image.width,
        prepared_image.height,
        prepared_image.image_data.len(),
        &prepared_image.mime_type,
        prepare_started.elapsed(),
    );
    let b64_image = prepared_image.b64_image;
    let image_data = prepared_image.image_data;
    let mime_type = prepared_image.mime_type;
    let original_bytes = prepared_image.original_bytes;

    let full_content;

    if Provider::from_wire(&provider) == Some(Provider::Ollama) {
        // Ollama Local API
        let (ollama_base_url, ui_language) = crate::APP
            .lock()
            .ok()
            .map(|app| {
                let config = app.config.clone();
                (config.ollama_base_url.clone(), config.ui_language.clone())
            })
            .unwrap_or_else(|| ("http://localhost:11434".to_string(), "en".to_string()));

        trace.mark_provider_started();
        // Same first-output/idle deadlines and blocked-read cancellation as
        // the other vision providers.
        let _deadline = super::client::first_token::FirstTokenGuard::new(
            streaming_enabled,
            request_timeout,
            &cancel_token,
        );
        return super::ollama::ollama_generate_vision(
            super::ollama::OllamaVisionRequest {
                base_url: &ollama_base_url,
                model: &model,
                prompt: &prompt,
                image_base64: &b64_image,
                streaming_enabled,
                ui_language: &ui_language,
                cancel_token: cancel_token.as_deref(),
            },
            on_chunk,
        );
    } else if Provider::from_wire(&provider) == Some(Provider::GeminiLive) {
        let ui_language = crate::APP
            .lock()
            .ok()
            .map(|app| app.config.ui_language.clone())
            .unwrap_or_else(|| "en".to_string());
        let live_image_bytes = original_bytes.unwrap_or(image_data);

        trace.mark_provider_started();
        return crate::api::gemini_live::gemini_live_generate(
            crate::api::gemini_live::GeminiLiveGenerateRequest {
                api_key: gemini_api_key.to_string(),
                model,
                text: prompt,
                instruction: String::new(),
                image_data: Some((live_image_bytes.to_vec(), mime_type)),
                audio_data: None,
                streaming_enabled,
                ui_language: &ui_language,
                cancel_token,
                request_timeout: request_timeout.map(|timeouts| timeouts.total),
            },
            on_chunk,
        );
    } else if Provider::from_wire(&provider) == Some(Provider::Qrserver) {
        // --- QR SERVER API ---
        // Non-LLM QR Code scanner - no API key required
        // Uses multipart form upload to api.qrserver.com

        let boundary = format!(
            "----WebKitFormBoundary{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );

        let mut body = Vec::new();

        // MAX_FILE_SIZE field
        body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
        body.extend_from_slice(b"Content-Disposition: form-data; name=\"MAX_FILE_SIZE\"\r\n\r\n");
        body.extend_from_slice(b"1048576\r\n");

        // File field
        body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
        body.extend_from_slice(
            b"Content-Disposition: form-data; name=\"file\"; filename=\"qrcode.png\"\r\n",
        );
        body.extend_from_slice(b"Content-Type: image/png\r\n\r\n");
        body.extend_from_slice(&image_data);
        body.extend_from_slice(b"\r\n");

        // End boundary
        body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());

        trace.mark_provider_started();
        let resp = UREQ_AGENT
            .post("https://api.qrserver.com/v1/read-qr-code/")
            .header(
                "Content-Type",
                &format!("multipart/form-data; boundary={}", boundary),
            )
            .send(&body)
            .map_err(|e| anyhow::anyhow!("QR Server API Error: {}", e))?;

        let json: serde_json::Value = resp
            .into_body()
            .read_json()
            .map_err(|e| anyhow::anyhow!("Failed to parse QR response: {}", e))?;

        // Response format: [{"type":"qrcode","symbol":[{"seq":0,"data":"content","error":null}]}]
        if let Some(first) = json.as_array().and_then(|a| a.first())
            && let Some(symbols) = first.get("symbol").and_then(|s| s.as_array())
            && let Some(first_symbol) = symbols.first()
        {
            if let Some(data) = first_symbol.get("data").and_then(|d| d.as_str())
                && !data.is_empty()
            {
                full_content = data.to_string();
                on_chunk(&full_content);
                return Ok(full_content);
            }
            // Check for error
            if let Some(error) = first_symbol.get("error").and_then(|e| e.as_str())
                && !error.is_empty()
            {
                return Err(QrNotFound(error.to_string()).into());
            }
        }

        return Err(QrNotFound("No QR code detected in image".into()).into());
    } else if Provider::from_wire(&provider) == Some(Provider::Google) {
        // Gemini API
        if gemini_api_key.trim().is_empty() {
            return Err(anyhow::anyhow!("NO_API_KEY:gemini"));
        }

        // Get UI language from config for thinking indicator
        let ui_language = crate::APP
            .lock()
            .ok()
            .map(|app| app.config.ui_language.clone())
            .unwrap_or_else(|| "en".to_string());

        let profile = crate::model_config::vision_request_profile("google", &model);
        let parts = request_policy::gemini_parts(profile, &prompt, &mime_type, &b64_image);

        trace.mark_provider_started();
        let mut retry_observer = |delay| trace.record_retry(delay);
        full_content = stream_gemini_generate(
            GeminiGenerateRequest {
                parts,
                model: &model,
                api_key: gemini_api_key,
                streaming: streaming_enabled,
                ui_language: &ui_language,
                cancel_token: &cancel_token,
                error_label: None,
                request_timeout,
                response_schema: response_schema.as_ref(),
                audio_transcription_config: None,
                media_resolution: request_policy::media_resolution(profile),
                enable_google_search: false,
                thinking_level: None,
                retry_observer: Some(&mut retry_observer),
            },
            on_chunk,
        )?;
    } else if Provider::from_wire(&provider) == Some(Provider::Nvidia) {
        // --- NVIDIA NIM API ---
        if nvidia_api_key.trim().is_empty() {
            return Err(anyhow::anyhow!("NO_API_KEY:nvidia"));
        }

        let ui_language = crate::APP
            .lock()
            .ok()
            .map(|app| app.config.ui_language.clone())
            .unwrap_or_else(|| "en".to_string());

        let payload = nvidia_vision_payload(
            &model,
            &prompt,
            &mime_type,
            &b64_image,
            streaming_enabled,
            response_schema.as_ref(),
        );

        trace.mark_provider_started();
        full_content = stream_openai_compat_payload(
            crate::api::NVIDIA_CHAT_COMPLETIONS_URL,
            &nvidia_api_key,
            payload,
            streaming_enabled,
            false,
            &ui_language,
            &cancel_token,
            request_timeout,
            "NVIDIA API Error",
            Some("nvidia"),
            |headers| record_usage_headers("nvidia", &model, headers),
            on_chunk,
        )?;
    } else if Provider::from_wire(&provider) == Some(Provider::OpenRouter) {
        // --- OPENROUTER API ---
        if openrouter_api_key.trim().is_empty() {
            return Err(anyhow::anyhow!("NO_API_KEY:openrouter"));
        }

        // Get UI language from config for thinking indicator
        let ui_language = crate::APP
            .lock()
            .ok()
            .map(|app| app.config.ui_language.clone())
            .unwrap_or_else(|| "en".to_string());

        let payload = openrouter_vision_payload(
            &model,
            &prompt,
            &mime_type,
            &b64_image,
            streaming_enabled,
            response_schema.as_ref(),
        );

        trace.mark_provider_started();
        full_content = stream_openai_compat_payload(
            "https://openrouter.ai/api/v1/chat/completions",
            &openrouter_api_key,
            payload,
            streaming_enabled,
            false,
            &ui_language,
            &cancel_token,
            request_timeout,
            "OpenRouter API Error",
            Some("openrouter"),
            |headers| record_usage_headers("openrouter", &model, headers),
            on_chunk,
        )?;
    } else if Provider::from_wire(&provider) == Some(Provider::Groq) {
        // Groq API
        if groq_api_key.trim().is_empty() {
            return Err(anyhow::anyhow!("NO_API_KEY:groq"));
        }

        let mut payload = groq_vision_payload(
            &model,
            &prompt,
            &mime_type,
            &b64_image,
            streaming_enabled,
            response_schema.as_ref(),
        );

        let payload_bytes = serde_json::to_vec(&payload)
            .map_err(|e| anyhow::anyhow!("Failed to encode Groq vision request: {e}"))?
            .len();
        println!(
            "[vision] Groq request model={model} mime={mime_type} image_bytes={} request_bytes={payload_bytes} limit={GROQ_SAFE_REQUEST_BYTES}",
            image_data.len(),
        );
        if payload_bytes > GROQ_SAFE_REQUEST_BYTES {
            return Err(anyhow::anyhow!(
                "Groq vision request exceeded the local byte limit: {payload_bytes} > {GROQ_SAFE_REQUEST_BYTES}"
            ));
        }

        trace.mark_provider_started();
        let _deadline = super::client::first_token::FirstTokenGuard::new(
            streaming_enabled,
            request_timeout,
            &cancel_token,
        );
        let resp = super::groq::send_chat(
            super::groq::ChatSend {
                endpoint: super::groq::CHAT_COMPLETIONS_URL,
                api_key: groq_api_key,
                request_timeout,
                cancel_token: &cancel_token,
                retry_short_rate_limit: true,
                transport_label: "Groq vision transport error",
            },
            &mut payload,
            |delay| trace.record_retry(delay),
        )?;
        if streaming_enabled {
            let mut reader = BufReader::new(resp.into_body().into_reader());
            full_content = crate::api::openai_compat::consume_content_stream(
                &mut reader,
                &cancel_token,
                on_chunk,
            )?;
            finish_stream(reader);
        } else {
            let root: serde_json::Value = resp.into_body().read_json().map_err(|e| {
                anyhow::anyhow!(
                    "PROVIDER_RESPONSE_INVALID:Malformed provider completion: {}",
                    e
                )
            })?;
            record_groq_json_usage(&model, &root);
            full_content = super::openai_compat::parse_chat_completion(&root)?;
            on_chunk(&full_content);
        }
    } else {
        anyhow::bail!("Unsupported vision provider: {provider}");
    }

    Ok(full_content)
}

#[cfg(test)]
mod live_tests;

#[cfg(test)]
mod diagnostic_tests;
