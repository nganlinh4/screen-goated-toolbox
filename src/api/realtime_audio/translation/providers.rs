use std::collections::HashSet;

use crate::api::client::{UREQ_RESPONSE_AGENT, record_groq_json_usage, record_usage_simple};
use crate::api::realtime_audio::state::TranslationRequest;
use crate::config::Config;
use crate::user_failure::UserFailure;

mod failure;
mod gtx;
mod patch_response;
use failure::{ProviderFailure, ProviderResult, checked_response, settle_attempt, unusable};
pub use gtx::translate_with_google_gtx;
use patch_response::parse_translation_response;

pub(super) struct TranslationKeys {
    pub(super) gemini: String,
    pub(super) groq: String,
    pub(super) nvidia: String,
}

impl TranslationKeys {
    /// The key a chain backend sends; `None` for providers the chain can't call.
    fn for_provider(&self, provider: &str) -> Option<&str> {
        match provider {
            "google" | "gemini-live" => Some(&self.gemini),
            "groq" => Some(&self.groq),
            "nvidia" => Some(&self.nvidia),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct ValidatedTranslationResponse {
    pub(super) finalized_translation: String,
    pub(super) draft_translation: String,
}

/// A usable translation, or the cause that matters most among the attempts.
pub(super) type TranslationResult = Result<ValidatedTranslationResponse, UserFailure>;

pub(super) fn translate_with_provider(
    current_model: &str,
    keys: &TranslationKeys,
    request: &TranslationRequest,
    target_language: &str,
    history_entries: &[(String, String)],
    text_chain: &[String],
    config: &Config,
) -> TranslationResult {
    if current_model == crate::model_config::REALTIME_TRANSLATION_MODEL_GTX {
        return gtx::translate_request(request, target_language);
    }

    translate_with_llm_chain(
        keys,
        request,
        target_language,
        history_entries,
        text_chain,
        config,
    )
}

fn translate_with_llm_chain(
    keys: &TranslationKeys,
    request: &TranslationRequest,
    target_language: &str,
    history_entries: &[(String, String)],
    text_chain: &[String],
    config: &Config,
) -> TranslationResult {
    let blocked_providers = HashSet::new();
    let mut failures = Vec::new();
    for model_id in text_chain {
        let Some(model) = crate::model_config::get_model_by_id(model_id) else {
            continue;
        };
        if !model.enabled {
            continue;
        }
        // A model without its key is passed over, never counted as a failure.
        let Some(api_key) = keys
            .for_provider(&model.provider)
            .filter(|key| !key.trim().is_empty())
        else {
            continue;
        };
        if crate::retry_model_chain::preflight_skip_reason(
            &model.id,
            &model.provider,
            config,
            &blocked_providers,
        )
        .is_some()
            || crate::retry_model_chain::claim_model_attempt(&model.id).is_some()
        {
            continue;
        }
        let history_bytes = history_entries
            .iter()
            .fold(0_u64, |total, (source, translated)| {
                total
                    .saturating_add(source.len() as u64)
                    .saturating_add(translated.len() as u64)
            });
        let request_bytes = history_bytes
            .saturating_add(request.pending_source.len() as u64)
            .saturating_add(request.finalized_source.len() as u64)
            .saturating_add(request.draft_source.len() as u64)
            .saturating_add(request.previous_draft_translation.len() as u64);
        let request_timeout = Some(crate::retry_model_chain::interactive_request_timeouts(
            &model.id,
            config,
            crate::retry_model_chain::InteractiveRequestWorkload {
                encoded_request_bytes: request_bytes,
                ..Default::default()
            },
        ));

        let result = match model.provider.as_str() {
            "google" => translate_with_google_model(
                api_key,
                &model.full_name,
                request,
                target_language,
                history_entries,
                request_timeout,
            ),
            "gemini-live" => translate_with_gemini_live(
                api_key,
                &model.full_name,
                request,
                target_language,
                history_entries,
                request_timeout,
            ),
            "groq" => translate_with_groq(
                api_key,
                &model.full_name,
                request,
                target_language,
                history_entries,
                request_timeout,
            ),
            "nvidia" => translate_with_nvidia(
                api_key,
                &model.full_name,
                request,
                target_language,
                history_entries,
                request_timeout,
            ),
            _ => continue,
        };

        match settle_attempt(&model.id, result) {
            Ok(response) => return Ok(response),
            Err(cause) => {
                let label = crate::overlay::process::chain::model_label(
                    &model.id,
                    &model.full_name,
                    config,
                );
                failures.push(UserFailure::from_text(&cause).at(&model.provider, Some(&label)));
            }
        }
    }
    Err(
        crate::overlay::process::chain::most_actionable(failures.iter())
            .cloned()
            .unwrap_or_else(|| {
                UserFailure::from_text("No text model in the priority chain could be tried")
            }),
    )
}

fn translate_with_google_model(
    api_key: &str,
    model_name: &str,
    request: &TranslationRequest,
    target_language: &str,
    history_entries: &[(String, String)],
    request_timeout: Option<crate::api::client::RequestTimeouts>,
) -> ProviderResult {
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model_name
    );
    let mut payload = serde_json::json!({
        "contents": [{
            "role": "user",
            "parts": [{
                "text": build_structured_prompt(request, target_language, history_entries)
            }]
        }],
        "generationConfig": {
            "responseMimeType": "application/json"
        }
    });
    if let Some(thinking_config) = crate::api::gemini_thinking_config(model_name) {
        payload["generationConfig"]["thinkingConfig"] = thinking_config;
    }

    let http_request = UREQ_RESPONSE_AGENT
        .post(&url)
        .header("x-goog-api-key", api_key);
    let http_request = crate::api::client::with_request_timeouts(http_request, request_timeout);
    let resp = checked_response("Gemini", http_request.send_json(payload))?;
    crate::api::client::record_usage_headers("google", model_name, resp.headers());

    let root: serde_json::Value = unusable(resp.into_body().read_json().ok())?;
    let parts = unusable(
        root.get("candidates")
            .and_then(|candidates| candidates.as_array()?.first()?.get("content")?.get("parts"))
            .and_then(serde_json::Value::as_array),
    )?;

    let mut json_text = String::new();
    for part in parts {
        if let Some(text) = part.get("text").and_then(|value| value.as_str()) {
            json_text.push_str(text);
        }
    }

    unusable(parse_translation_response(&json_text, request))
}

fn translate_with_gemini_live(
    api_key: &str,
    model_name: &str,
    request: &TranslationRequest,
    target_language: &str,
    history_entries: &[(String, String)],
    request_timeout: Option<crate::api::client::RequestTimeouts>,
) -> ProviderResult {
    let prompt = build_structured_prompt(request, target_language, history_entries);
    let text = crate::api::gemini_live::gemini_live_generate(
        crate::api::gemini_live::GeminiLiveGenerateRequest {
            api_key: api_key.to_string(),
            model: model_name.to_string(),
            text: prompt,
            instruction: String::new(),
            image_data: None,
            audio_data: None,
            streaming_enabled: false,
            ui_language: "",
            cancel_token: None,
            request_timeout: request_timeout.map(|timeouts| timeouts.total),
        },
        |_| {},
    )
    .map_err(|error| ProviderFailure::Request(format!("{error:#}")))?;
    unusable(parse_translation_response(&text, request))
}

fn translate_with_groq(
    api_key: &str,
    model_name: &str,
    request: &TranslationRequest,
    target_language: &str,
    history_entries: &[(String, String)],
    request_timeout: Option<crate::api::client::RequestTimeouts>,
) -> ProviderResult {
    let schema = live_translate_response_format()["json_schema"]["schema"].clone();
    let mut payload = serde_json::json!({
        "model": model_name,
        "messages": build_chat_messages(request, target_language, history_entries),
        "stream": false,
        "max_tokens": 512,
        "response_format": crate::api::groq::structured_response_format(
            model_name,
            "live_translate_patches",
            schema,
        ),
    });
    crate::api::apply_ordinary_openai_reasoning_policy(&mut payload, "groq", model_name);

    let http_request = UREQ_RESPONSE_AGENT
        .post("https://api.groq.com/openai/v1/chat/completions")
        .header("Authorization", &format!("Bearer {}", api_key))
        .header("Content-Type", "application/json");
    let http_request = crate::api::client::with_request_timeouts(http_request, request_timeout);
    let sent = http_request.send_json(payload);
    if let Ok(resp) = &sent {
        record_usage_simple(resp.headers(), model_name);
    }
    let resp = checked_response("Groq", sent)?;
    let root: serde_json::Value = unusable(resp.into_body().read_json().ok())?;
    record_groq_json_usage(model_name, &root);
    let content = unusable(chat_message_content(&root))?;

    unusable(parse_translation_response(content, request))
}

fn chat_message_content(root: &serde_json::Value) -> Option<&str> {
    root.get("choices")?
        .as_array()?
        .first()?
        .get("message")?
        .get("content")?
        .as_str()
}

fn translate_with_nvidia(
    api_key: &str,
    model_name: &str,
    request: &TranslationRequest,
    target_language: &str,
    history_entries: &[(String, String)],
    request_timeout: Option<crate::api::client::RequestTimeouts>,
) -> ProviderResult {
    let mut payload = serde_json::json!({
        "model": model_name,
        "messages": build_chat_messages(request, target_language, history_entries),
        "stream": false,
        "max_tokens": 512,
        "temperature": 0,
        "response_format": live_translate_response_format(),
    });
    crate::api::apply_ordinary_openai_reasoning_policy(&mut payload, "nvidia", model_name);

    let http_request = UREQ_RESPONSE_AGENT
        .post(crate::api::NVIDIA_CHAT_COMPLETIONS_URL)
        .header("Authorization", &format!("Bearer {api_key}"))
        .header("Content-Type", "application/json");
    let http_request = crate::api::client::with_request_timeouts(http_request, request_timeout);
    let resp = checked_response("NVIDIA", http_request.send_json(payload))?;
    crate::api::client::record_usage_headers("nvidia", model_name, resp.headers());
    let root: serde_json::Value = unusable(resp.into_body().read_json().ok())?;
    let content = unusable(chat_message_content(&root))?;
    unusable(parse_translation_response(content, request))
}

fn build_chat_messages(
    request: &TranslationRequest,
    target_language: &str,
    history_entries: &[(String, String)],
) -> Vec<serde_json::Value> {
    let mut messages = Vec::new();
    messages.push(serde_json::json!({
        "role": "system",
        "content": "You translate live transcript windows into JSON source patches. Respond with JSON only."
    }));
    for (source, translation) in history_entries {
        messages.push(serde_json::json!({
            "role": "user",
            "content": format!("Translate to {}:\n{}", target_language, source)
        }));
        messages.push(serde_json::json!({
            "role": "assistant",
            "content": translation
        }));
    }
    messages.push(serde_json::json!({
        "role": "user",
        "content": build_structured_prompt(request, target_language, history_entries)
    }));
    messages
}

fn build_structured_prompt(
    request: &TranslationRequest,
    target_language: &str,
    history_entries: &[(String, String)],
) -> String {
    let history_json: Vec<serde_json::Value> = history_entries
        .iter()
        .map(|(source, translation)| {
            serde_json::json!({
                "source": source,
                "translation": translation,
            })
        })
        .collect();

    let mut expected_patches = Vec::new();
    if !request.finalized_source.is_empty() {
        expected_patches.push(serde_json::json!({
            "sourceStart": request.source_start,
            "sourceEnd": request.finalized_source_end,
            "state": "final",
        }));
    }
    if !request.draft_source.is_empty() {
        expected_patches.push(serde_json::json!({
            "sourceStart": request.draft_source_start(),
            "sourceEnd": request.source_end,
            "state": "draft",
        }));
    }

    let window_json = serde_json::json!({
        "sourceStart": request.source_start,
        "sourceEnd": request.source_end,
        "pendingSource": request.pending_source,
        "finalizedSource": request.finalized_source,
        "draftSource": request.draft_source,
        "previousDraftTranslation": request.previous_draft_translation,
    });

    format!(
        "You are a professional live translator.\n\
Translate only the provided source window into {target_language}.\n\
Return JSON with a single key named patches.\n\
Each patch must keep the exact sourceStart/sourceEnd values from expectedPatches.\n\
Use state=\"final\" for the finalized source span and state=\"draft\" for the trailing unfinished span.\n\
Do not add commentary, markdown, or extra keys.\n\n\
Recent committed context:\n{history}\n\n\
Current source window:\n{window}\n\n\
Expected patches:\n{patches}",
        target_language = target_language,
        history = serde_json::Value::Array(history_json),
        window = window_json,
        patches = serde_json::Value::Array(expected_patches),
    )
}

fn live_translate_response_format() -> serde_json::Value {
    serde_json::json!({
        "type": "json_schema",
        "json_schema": {
            "name": "live_translate_patches",
            "strict": true,
            "schema": {
                "type": "object",
                "properties": {
                    "patches": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "sourceStart": { "type": "integer" },
                                "sourceEnd": { "type": "integer" },
                                "state": { "type": "string", "enum": ["final", "draft"] },
                                "translation": { "type": "string" }
                            },
                            "required": ["sourceStart", "sourceEnd", "state", "translation"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["patches"],
                "additionalProperties": false
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_without_a_key_are_passed_over_not_reported() {
        let config = Config::default();
        let keys = TranslationKeys {
            gemini: String::new(),
            groq: " ".to_string(),
            nvidia: String::new(),
        };
        let chain = crate::retry_model_chain::RetryChainKind::TextToText.effective_chain(&config);
        assert!(!chain.is_empty());
        let mut state = crate::api::realtime_audio::state::RealtimeState::new();
        state.append_transcript("Source sentence.");
        let request = state.get_translation_request().unwrap();
        let failure =
            translate_with_llm_chain(&keys, &request, "English", &[], &chain, &config).unwrap_err();
        // Only real attempts count: no key is never the reported cause.
        assert_eq!(failure.kind, crate::user_failure::FailureKind::Other);
    }
}
