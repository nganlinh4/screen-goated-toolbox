use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::api::client::UREQ_AGENT;
use crate::api::gemini_live::{GeminiLiveGenerateRequest, gemini_live_generate};
use crate::api::ollama::ollama_generate_text_cancellable;
use crate::config::Config;
use crate::model_config::ModelConfig;

use super::translation_openai::{post_groq_chat, post_openai_compat_chat};
use super::types::{SubtitleTranslationItemRequest, SubtitleTranslationResultItem};

/// Error returned when the job was cancelled before or during a request.
pub const SUBTITLE_TRANSLATION_CANCELLED: &str = "Subtitle translation cancelled";

/// Upper bound for one Gemini Live chunk, matching the 120 s HTTP agent bound
/// the other providers already have.
const LIVE_TRANSLATION_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug)]
pub struct TranslationConversationTurn {
    pub user_payload: String,
    pub assistant_payload: String,
}

#[derive(Clone, Debug)]
pub struct ValidatedSubtitleTranslationResponse {
    pub items: Vec<SubtitleTranslationResultItem>,
    pub user_payload: String,
    pub assistant_payload: String,
}

#[derive(serde::Deserialize)]
struct TranslationResponsePayload {
    items: Vec<TranslationResponseItem>,
}

#[derive(serde::Deserialize)]
struct TranslationResponseItem {
    id: String,
    #[serde(rename = "translatedText")]
    translated_text: String,
}

pub fn translate_subtitle_chunk(
    config: &Config,
    model: &ModelConfig,
    target_language: &str,
    instructions: Option<&str>,
    items: &[SubtitleTranslationItemRequest],
    history: &[TranslationConversationTurn],
    cancelled: &Arc<AtomicBool>,
) -> Result<ValidatedSubtitleTranslationResponse, String> {
    if cancelled.load(Ordering::SeqCst) {
        return Err(SUBTITLE_TRANSLATION_CANCELLED.to_string());
    }
    let user_payload = build_user_payload(target_language, items);
    let assistant_payload = match model.provider.as_str() {
        "google" => translate_with_google(
            config,
            model,
            target_language,
            instructions,
            &user_payload,
            history,
        )?,
        "gemini-live" => translate_with_gemini_live(
            config,
            model,
            target_language,
            instructions,
            &user_payload,
            history,
            cancelled,
        )?,
        "openrouter" => translate_with_openrouter(
            config,
            model,
            target_language,
            instructions,
            &user_payload,
            history,
        )?,
        "ollama" => translate_with_ollama(
            config,
            model,
            target_language,
            instructions,
            &user_payload,
            history,
            cancelled,
        )?,
        "groq" => translate_with_groq(
            config,
            model,
            target_language,
            instructions,
            &user_payload,
            history,
            cancelled,
        )?,
        provider => {
            return Err(format!(
                "Unsupported subtitle translation provider: {provider}"
            ));
        }
    };
    let validated = validate_translation_payload(&assistant_payload, items)?;
    Ok(ValidatedSubtitleTranslationResponse {
        items: validated,
        user_payload,
        assistant_payload,
    })
}

pub fn translate_subtitle_chunk_with_gtx(
    target_language: &str,
    items: &[SubtitleTranslationItemRequest],
) -> Result<ValidatedSubtitleTranslationResponse, String> {
    let user_payload = build_user_payload(target_language, items);
    let mut translated_items = Vec::with_capacity(items.len());
    for item in items {
        let text = item.text.trim();
        if text.is_empty() {
            return Err(format!(
                "GTX subtitle translation received empty text for subtitle '{}'",
                item.id
            ));
        }
        let translated =
            crate::api::google_translate::translate_with_google_gtx(text, target_language)
                .map_err(|error| format!("GTX subtitle translation failed: {error:#}"))?;
        let translated = translated.trim();
        if translated.is_empty() {
            return Err(format!(
                "GTX subtitle translation returned empty text for subtitle '{}'",
                item.id
            ));
        }
        translated_items.push(SubtitleTranslationResultItem {
            id: item.id.clone(),
            clip_id: item.clip_id.clone(),
            translated_text: translated.to_string(),
        });
    }
    let assistant_payload = serde_json::to_string(&serde_json::json!({
        "items": translated_items
            .iter()
            .map(|item| serde_json::json!({
                "id": item.id,
                "translatedText": item.translated_text,
            }))
            .collect::<Vec<_>>(),
    }))
    .map_err(|error| format!("Serialize GTX subtitle translation response: {error}"))?;
    Ok(ValidatedSubtitleTranslationResponse {
        items: translated_items,
        user_payload,
        assistant_payload,
    })
}

fn build_system_instruction(target_language: &str, instructions: Option<&str>) -> String {
    let mut prompt = format!(
        "You are translating subtitle segments inside one continuous conversation.\n\
Keep wording, terminology, named entities, tone, and references consistent with prior chunks.\n\
Translate every item into {target_language}.\n\
Return JSON only with this exact shape: {{\"items\":[{{\"id\":\"...\",\"translatedText\":\"...\"}}]}}.\n\
Rules:\n\
- Return every requested id exactly once, in the same order.\n\
- Do not omit items.\n\
- Do not add commentary or markdown.\n\
- translatedText must never be empty.\n\
- Preserve natural subtitle phrasing and punctuation."
    );
    if let Some(instructions) = instructions
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        prompt.push_str("\n\nUser translation instructions:\n");
        prompt.push_str(instructions);
    }
    prompt
}

fn build_user_payload(target_language: &str, items: &[SubtitleTranslationItemRequest]) -> String {
    let request_items: Vec<serde_json::Value> = items
        .iter()
        .map(|item| {
            serde_json::json!({
                "id": item.id,
                "text": item.text,
                "sourceName": item.source_name,
            })
        })
        .collect();
    format!(
        "Target language: {target_language}\n\
Translate the following subtitle items from the same ongoing conversation.\n\
Return JSON only.\n\
Current chunk:\n{}",
        serde_json::json!({ "items": request_items })
    )
}

fn build_chat_messages(
    target_language: &str,
    instructions: Option<&str>,
    user_payload: &str,
    history: &[TranslationConversationTurn],
) -> Vec<serde_json::Value> {
    let mut messages = Vec::new();
    messages.push(serde_json::json!({
        "role": "system",
        "content": build_system_instruction(target_language, instructions),
    }));
    for turn in history {
        messages.push(serde_json::json!({
            "role": "user",
            "content": turn.user_payload,
        }));
        messages.push(serde_json::json!({
            "role": "assistant",
            "content": turn.assistant_payload,
        }));
    }
    messages.push(serde_json::json!({
        "role": "user",
        "content": user_payload,
    }));
    messages
}

fn strip_json_fence(payload: &str) -> &str {
    let trimmed = payload.trim();
    let without_prefix = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .unwrap_or(trimmed);
    without_prefix
        .strip_suffix("```")
        .unwrap_or(without_prefix)
        .trim()
}

fn validate_translation_payload(
    payload: &str,
    expected_items: &[SubtitleTranslationItemRequest],
) -> Result<Vec<SubtitleTranslationResultItem>, String> {
    let cleaned = strip_json_fence(payload);
    if cleaned.is_empty() {
        return Err("Structured translation response was empty".to_string());
    }
    let parsed: TranslationResponsePayload = serde_json::from_str(cleaned)
        .map_err(|error| format!("Failed to parse structured translation JSON: {error}"))?;
    if parsed.items.len() != expected_items.len() {
        return Err(format!(
            "Structured translation returned {} item(s) for {} requested subtitle(s)",
            parsed.items.len(),
            expected_items.len()
        ));
    }

    let mut validated = Vec::with_capacity(parsed.items.len());
    for (expected, actual) in expected_items.iter().zip(parsed.items.iter()) {
        if actual.id != expected.id {
            return Err(format!(
                "Structured translation returned id '{}' but expected '{}'",
                actual.id, expected.id
            ));
        }
        let translated_text = actual.translated_text.trim();
        if translated_text.is_empty() {
            return Err(format!(
                "Structured translation returned empty text for subtitle '{}'",
                expected.id
            ));
        }
        validated.push(SubtitleTranslationResultItem {
            id: expected.id.clone(),
            clip_id: expected.clip_id.clone(),
            translated_text: translated_text.to_string(),
        });
    }

    Ok(validated)
}

fn translate_with_google(
    config: &Config,
    model: &ModelConfig,
    target_language: &str,
    instructions: Option<&str>,
    user_payload: &str,
    history: &[TranslationConversationTurn],
) -> Result<String, String> {
    if config.gemini_api_key.trim().is_empty() {
        return Err("NO_API_KEY:google".to_string());
    }

    let mut contents = Vec::new();
    for turn in history {
        contents.push(serde_json::json!({
            "role": "user",
            "parts": [{ "text": turn.user_payload }],
        }));
        contents.push(serde_json::json!({
            "role": "model",
            "parts": [{ "text": turn.assistant_payload }],
        }));
    }
    contents.push(serde_json::json!({
        "role": "user",
        "parts": [{ "text": user_payload }],
    }));

    let mut payload = serde_json::json!({
        "systemInstruction": {
            "parts": [{ "text": build_system_instruction(target_language, instructions) }]
        },
        "contents": contents,
        "generationConfig": {
            "responseMimeType": "application/json"
        }
    });
    if let Some(thinking_config) = crate::api::gemini_thinking_config(&model.full_name) {
        payload["generationConfig"]["thinkingConfig"] = thinking_config;
    }

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model.full_name
    );
    let response = UREQ_AGENT
        .post(&url)
        .header("x-goog-api-key", &config.gemini_api_key)
        .send_json(payload)
        .map_err(|error| format!("Google subtitle translation failed: {error}"))?;
    let root: serde_json::Value = response
        .into_body()
        .read_json()
        .map_err(|error| format!("Google subtitle translation JSON failed: {error}"))?;
    let parts = root
        .get("candidates")
        .and_then(|value| value.as_array())
        .and_then(|items| items.first())
        .and_then(|value| value.get("content"))
        .and_then(|value| value.get("parts"))
        .and_then(|value| value.as_array())
        .ok_or_else(|| "Google subtitle translation returned no content".to_string())?;
    let mut json_text = String::new();
    for part in parts {
        if let Some(text) = part.get("text").and_then(|value| value.as_str()) {
            json_text.push_str(text);
        }
    }
    Ok(json_text)
}

fn translate_with_groq(
    config: &Config,
    model: &ModelConfig,
    target_language: &str,
    instructions: Option<&str>,
    user_payload: &str,
    history: &[TranslationConversationTurn],
    cancelled: &Arc<AtomicBool>,
) -> Result<String, String> {
    if config.api_key.trim().is_empty() {
        return Err("NO_API_KEY:groq".to_string());
    }
    let schema = subtitle_translation_response_format()["json_schema"]["schema"].clone();
    let mut payload = serde_json::json!({
        "model": model.full_name,
        "messages": build_chat_messages(target_language, instructions, user_payload, history),
        "stream": false,
        "response_format": crate::api::groq::structured_response_format(
            &model.full_name,
            "subtitle_translation_items",
            schema,
        ),
    });
    crate::api::apply_ordinary_openai_reasoning_policy(&mut payload, "groq", &model.full_name);
    post_groq_chat(
        crate::api::groq::CHAT_COMPLETIONS_URL,
        &config.api_key,
        payload,
        cancelled,
    )
}

fn subtitle_translation_response_format() -> serde_json::Value {
    serde_json::json!({
        "type": "json_schema",
        "json_schema": {
            "name": "subtitle_translation_items",
            "strict": true,
            "schema": {
                "type": "object",
                "properties": {
                    "items": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string" },
                                "translatedText": { "type": "string" }
                            },
                            "required": ["id", "translatedText"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["items"],
                "additionalProperties": false
            }
        }
    })
}
fn translate_with_openrouter(
    config: &Config,
    model: &ModelConfig,
    target_language: &str,
    instructions: Option<&str>,
    user_payload: &str,
    history: &[TranslationConversationTurn],
) -> Result<String, String> {
    if config.openrouter_api_key.trim().is_empty() {
        return Err("NO_API_KEY:openrouter".to_string());
    }
    let mut payload = serde_json::json!({
        "model": model.full_name,
        "messages": build_chat_messages(target_language, instructions, user_payload, history),
        "stream": false,
    });
    let structured_output =
        crate::model_config::vision_request_profile("openrouter", &model.full_name)
            .structured_output;
    if matches!(
        structured_output,
        crate::model_config::StructuredOutputPolicy::JsonObject
            | crate::model_config::StructuredOutputPolicy::StrictJsonSchema
    ) {
        payload["response_format"] = serde_json::json!({ "type": "json_object" });
    }
    crate::api::apply_ordinary_openrouter_reasoning_policy(&mut payload, &model.full_name);
    post_openai_compat_chat(
        "https://openrouter.ai/api/v1/chat/completions",
        &config.openrouter_api_key,
        "OpenRouter",
        payload,
        &[
            ("HTTP-Referer", "https://screen-goated-toolbox.local"),
            ("X-Title", "Screen Goated Toolbox"),
        ],
        Some(("openrouter", &model.full_name)),
    )
}

fn translate_with_gemini_live(
    config: &Config,
    model: &ModelConfig,
    target_language: &str,
    instructions: Option<&str>,
    user_payload: &str,
    history: &[TranslationConversationTurn],
    cancelled: &Arc<AtomicBool>,
) -> Result<String, String> {
    if config.gemini_api_key.trim().is_empty() {
        return Err("NO_API_KEY:gemini-live".to_string());
    }
    let prompt = if history.is_empty() {
        user_payload.to_string()
    } else {
        let history_block = history
            .iter()
            .enumerate()
            .map(|(index, turn)| {
                format!(
                    "Previous chunk {} request:\n{}\nPrevious chunk {} response:\n{}",
                    index + 1,
                    turn.user_payload,
                    index + 1,
                    turn.assistant_payload
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        format!("{history_block}\n\nCurrent chunk request:\n{user_payload}")
    };
    gemini_live_generate(
        GeminiLiveGenerateRequest {
            api_key: config.gemini_api_key.clone(),
            model: model.full_name.clone(),
            text: prompt,
            instruction: build_system_instruction(target_language, instructions),
            image_data: None,
            audio_data: None,
            streaming_enabled: false,
            ui_language: &config.ui_language,
            cancel_token: Some(cancelled.clone()),
            request_timeout: Some(LIVE_TRANSLATION_TIMEOUT),
        },
        |_| {},
    )
    .map_err(|error| {
        if cancelled.load(Ordering::SeqCst) {
            SUBTITLE_TRANSLATION_CANCELLED.to_string()
        } else {
            format!("Gemini Live subtitle translation failed: {error}")
        }
    })
}

fn translate_with_ollama(
    config: &Config,
    model: &ModelConfig,
    target_language: &str,
    instructions: Option<&str>,
    user_payload: &str,
    history: &[TranslationConversationTurn],
    cancelled: &AtomicBool,
) -> Result<String, String> {
    let prompt = if history.is_empty() {
        format!(
            "{}\n\n{}",
            build_system_instruction(target_language, instructions),
            user_payload
        )
    } else {
        let history_block = history
            .iter()
            .enumerate()
            .map(|(index, turn)| {
                format!(
                    "Conversation turn {} user:\n{}\nConversation turn {} assistant:\n{}",
                    index + 1,
                    turn.user_payload,
                    index + 1,
                    turn.assistant_payload
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        format!(
            "{}\n\n{}\n\nCurrent chunk request:\n{}",
            build_system_instruction(target_language, instructions),
            history_block,
            user_payload
        )
    };
    ollama_generate_text_cancellable(
        &config.ollama_base_url,
        &model.full_name,
        &prompt,
        false,
        &config.ui_language,
        Some(cancelled),
        |_| {},
    )
    .map_err(|error| {
        if cancelled.load(Ordering::SeqCst) {
            SUBTITLE_TRANSLATION_CANCELLED.to_string()
        } else {
            format!("Ollama subtitle translation failed: {error}")
        }
    })
}
