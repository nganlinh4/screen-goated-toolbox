//! Live web search capability for Computer Control (Brain Worker and Live).
//!
//! Uses verified free-tier search-capable endpoints in order (Groq
//! `openai/gpt-oss-120b` with `browser_search` when configured, falling back
//! to Google `gemini-robotics-er-2-preview` with `googleSearch`).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail, ensure};
use serde_json::{Value, json};

use super::api_key;
use crate::api::client::RequestTimeouts;
use crate::api::gemini_generate::{GeminiGenerateRequest, stream_gemini_generate};
use crate::overlay::computer_control::race::Cancel;
use crate::overlay::computer_control::{diary, trace};
use crate::retry_model_chain as chain;

const SEARCH_TIMEOUT: Duration = Duration::from_secs(18);
const GROQ_MODEL_ID: &str = "groq-gpt-oss-120b-text";
const GROQ_API_MODEL: &str = "openai/gpt-oss-120b";
const GEMINI_SEARCH_MODEL_ID: &str = "google-gemini-robotics-er-2-text";
const GEMINI_SEARCH_API_MODEL: &str = "gemini-robotics-er-2-preview";
const MAX_RESULT_CHARS: usize = 3_500;

const BRIEF: &str = "Answer the query using live web search results. State concrete facts, \
    exact titles, dates, numbers, and source URLs when relevant. Be concise and direct. \
    If sources conflict or no reliable result exists, say so plainly.";

/// Run a cancellable live web search across available free-tier search providers.
pub(super) fn run(query: &str, cancel: &Cancel) -> Result<String> {
    let query = query.trim();
    ensure!(!query.is_empty(), "search query is missing");
    let started = Instant::now();
    let mut last_error: Option<anyhow::Error> = None;

    let groq_key = super::groq_api_key();
    if !groq_key.is_empty() && !cancel.load(Ordering::SeqCst) {
        match search_groq(&groq_key, query, cancel) {
            Ok(answer) => {
                trace::event!(
                    "event=web_search provider=groq chars={} duration_ms={}",
                    answer.chars().count(),
                    started.elapsed().as_millis()
                );
                diary::note("search", || format!("groq: {answer}"));
                return Ok(answer);
            }
            Err(error) => {
                crate::log_info!("[Control] groq web search failed: {error:#}");
                last_error = Some(error);
            }
        }
    }

    if cancel.load(Ordering::SeqCst) {
        bail!("web search stopped");
    }

    let gemini_key = api_key()?;
    match search_gemini(&gemini_key, query, cancel) {
        Ok(answer) => {
            trace::event!(
                "event=web_search provider=gemini chars={} duration_ms={}",
                answer.chars().count(),
                started.elapsed().as_millis()
            );
            diary::note("search", || format!("gemini: {answer}"));
            Ok(answer)
        }
        Err(error) => {
            crate::log_info!("[Control] gemini web search failed: {error:#}");
            Err(last_error.map_or(error, |prev| anyhow!("{prev:#}")))
        }
    }
}

fn search_groq(key: &str, query: &str, cancel: &Cancel) -> Result<String> {
    if let Some(reason) = chain::claim_model_attempt(GROQ_MODEL_ID) {
        bail!("{reason}");
    }
    let prompt = format!("{BRIEF}\n\nQuery: {query}");
    let mut payload = json!({
        "model": GROQ_API_MODEL,
        "messages": [{ "role": "user", "content": prompt }],
        "tools": [{ "type": "browser_search" }],
        "tool_choice": "required",
        "max_completion_tokens": 768,
        "stream": false
    });
    let result = crate::api::groq::send_chat(
        crate::api::groq::ChatSend {
            endpoint: crate::api::groq::CHAT_COMPLETIONS_URL,
            api_key: key,
            request_timeout: Some(RequestTimeouts::uniform(SEARCH_TIMEOUT)),
            cancel_token: &Some(Arc::clone(cancel)),
            retry_short_rate_limit: false,
            transport_label: "control web search",
        },
        &mut payload,
        |_| {},
    )
    .and_then(|resp| {
        let root: Value = resp.into_body().read_json()?;
        let content = crate::api::openai_compat::parse_chat_completion(&root)?;
        let trimmed = content.trim();
        ensure!(!trimmed.is_empty(), "empty search answer");
        Ok(trim_chars(trimmed, MAX_RESULT_CHARS))
    });
    record_outcome(GROQ_MODEL_ID, &result, cancel);
    result
}

fn search_gemini(key: &str, query: &str, cancel: &Cancel) -> Result<String> {
    if let Some(reason) = chain::claim_model_attempt(GEMINI_SEARCH_MODEL_ID) {
        bail!("{reason}");
    }
    let parts = json!([
        { "text": BRIEF },
        { "text": format!("Query: {query}") }
    ]);
    let result = stream_gemini_generate(
        GeminiGenerateRequest {
            parts,
            model: GEMINI_SEARCH_API_MODEL,
            api_key: key,
            streaming: true,
            ui_language: "en",
            cancel_token: &Some(Arc::clone(cancel)),
            error_label: Some("web_search"),
            request_timeout: Some(RequestTimeouts::uniform(SEARCH_TIMEOUT)),
            response_schema: None,
            audio_transcription_config: None,
            media_resolution: None,
            enable_google_search: true,
            thinking_level: None,
            retry_observer: None,
        },
        &mut |_| {},
    )
    .and_then(|text| {
        let trimmed = text.trim();
        ensure!(!trimmed.is_empty(), "empty search answer");
        Ok(trim_chars(trimmed, MAX_RESULT_CHARS))
    });
    record_outcome(GEMINI_SEARCH_MODEL_ID, &result, cancel);
    result
}

fn record_outcome(model_id: &str, result: &Result<String>, cancel: &Cancel) {
    if result.is_ok() {
        chain::record_model_success(model_id);
    } else if cancel.load(Ordering::SeqCst) {
        chain::release_model_probe(model_id);
    } else if let Err(error) = result {
        // Content-specific recitation blocks do not indicate a provider outage;
        // release the probe without cooling down subsequent unrelated searches.
        let text = format!("{error:#}");
        if text.contains("RECITATION") {
            chain::release_model_probe(model_id);
        } else {
            chain::record_chain_failure(model_id, &chain::ChainFailure::of_error(error));
        }
    }
}

fn trim_chars(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_is_rejected_without_network() {
        let cancel = Cancel::default();
        assert!(run("   ", &cancel).is_err());
    }
}
