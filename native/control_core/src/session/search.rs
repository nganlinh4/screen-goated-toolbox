//! Cancellable live web search over `HostTransport` (Groq `browser_search`
//! falling back to Gemini `googleSearch`), skipping cooldown on `RECITATION`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail, ensure};
use serde_json::{Value, json};

use crate::host::{Cancel, HostRuntime, HostTransport};
use crate::retry::ChainFailure;
use crate::{diary, trace_event};

const SEARCH_TIMEOUT: Duration = Duration::from_secs(18);
const GROQ_CHAT_URL: &str = "https://api.groq.com/openai/v1/chat/completions";
const GROQ_MODEL_ID: &str = "groq-search";
const GEMINI_SEARCH_MODEL_ID: &str = "gemini-search";
const MAX_RESULT_CHARS: usize = 3_500;

const BRIEF: &str = "Answer the query using live web search results. State concrete facts, \
    exact titles, dates, numbers, and source URLs when relevant. Be concise and direct. \
    If sources conflict or no reliable result exists, say so plainly.";

pub(crate) fn run(
    transport: &Arc<dyn HostTransport>,
    runtime: &Arc<dyn HostRuntime>,
    query: &str,
    cancel: &Cancel,
) -> Result<String> {
    let query = query.trim();
    ensure!(!query.is_empty(), "search query is missing");
    let started = Instant::now();
    let mut last_error: Option<anyhow::Error> = None;

    let catalog = runtime.catalog();
    if let (Some(groq_key), Some(groq_model)) = (
        runtime.api_key("groq").filter(|k| !k.trim().is_empty()),
        catalog
            .groq_search_model
            .as_deref()
            .filter(|m| !m.trim().is_empty()),
    ) && !cancel.is_set()
    {
        match search_groq(
            transport,
            runtime.as_ref(),
            &groq_key,
            groq_model,
            query,
            cancel,
        ) {
            Ok(answer) => {
                trace_event!(
                    "event=web_search provider=groq chars={} duration_ms={}",
                    answer.chars().count(),
                    started.elapsed().as_millis()
                );
                diary::note("search", || format!("groq: {answer}"));
                return Ok(answer);
            }
            Err(error) => {
                runtime.log(&format!("[Control] groq web search failed: {error:#}"));
                last_error = Some(error);
            }
        }
    }

    if cancel.is_set() {
        bail!("web search stopped");
    }

    let gemini_key = runtime
        .api_key("google")
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| anyhow!("NO_API_KEY:google"))?;
    let gemini_model = catalog.gemini_search_model.trim();
    ensure!(!gemini_model.is_empty(), "gemini search model is missing");
    match search_gemini(
        transport,
        runtime.as_ref(),
        &gemini_key,
        gemini_model,
        query,
        cancel,
    ) {
        Ok(answer) => {
            trace_event!(
                "event=web_search provider=gemini chars={} duration_ms={}",
                answer.chars().count(),
                started.elapsed().as_millis()
            );
            diary::note("search", || format!("gemini: {answer}"));
            Ok(answer)
        }
        Err(error) => {
            runtime.log(&format!("[Control] gemini web search failed: {error:#}"));
            Err(last_error.map_or(error, |prev| anyhow!("{prev:#}")))
        }
    }
}

fn search_groq(
    transport: &Arc<dyn HostTransport>,
    runtime: &dyn HostRuntime,
    key: &str,
    api_model: &str,
    query: &str,
    cancel: &Cancel,
) -> Result<String> {
    if let Err(reason) = runtime.claim_model_attempt(GROQ_MODEL_ID) {
        bail!("{reason}");
    }
    let prompt = format!("{BRIEF}\n\nQuery: {query}");
    let payload = json!({
        "model": api_model,
        "messages": [{ "role": "user", "content": prompt }],
        "tools": [{ "type": "browser_search" }],
        "tool_choice": "required",
        "max_completion_tokens": 768,
        "stream": false
    });
    let headers = vec![
        ("authorization".to_string(), format!("Bearer {key}")),
        ("content-type".to_string(), "application/json".to_string()),
    ];
    let result = transport
        .http_post_json(
            GROQ_CHAT_URL,
            &headers,
            &payload.to_string(),
            SEARCH_TIMEOUT,
            cancel,
        )
        .and_then(|resp| {
            if !resp.is_success() {
                bail!("Groq search HTTP {}: {}", resp.status, resp.body);
            }
            let root: Value = resp.json()?;
            let content = root
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            ensure!(!content.is_empty(), "empty search answer");
            Ok(trim_chars(content, MAX_RESULT_CHARS))
        });
    record_outcome(runtime, GROQ_MODEL_ID, &result, cancel);
    result
}

fn search_gemini(
    transport: &Arc<dyn HostTransport>,
    runtime: &dyn HostRuntime,
    key: &str,
    api_model: &str,
    query: &str,
    cancel: &Cancel,
) -> Result<String> {
    if let Err(reason) = runtime.claim_model_attempt(GEMINI_SEARCH_MODEL_ID) {
        bail!("{reason}");
    }
    let request = json!({
        "contents": [{
            "role": "user",
            "parts": [
                { "text": BRIEF },
                { "text": format!("Query: {query}") }
            ]
        }],
        "tools": [{ "googleSearch": {} }]
    });
    let result = transport
        .gemini_generate_stream(
            api_model,
            key,
            &request,
            SEARCH_TIMEOUT,
            cancel,
            &mut |_| {},
        )
        .and_then(|text| {
            let trimmed = text.trim();
            ensure!(!trimmed.is_empty(), "empty search answer");
            Ok(trim_chars(trimmed, MAX_RESULT_CHARS))
        });
    record_outcome(runtime, GEMINI_SEARCH_MODEL_ID, &result, cancel);
    result
}

fn record_outcome(
    runtime: &dyn HostRuntime,
    model_id: &str,
    result: &Result<String>,
    cancel: &Cancel,
) {
    if result.is_ok() {
        runtime.record_model_success(model_id);
    } else if cancel.is_set() {
        runtime.release_model_probe(model_id);
    } else if let Err(error) = result {
        // Content-specific recitation blocks do not indicate a provider outage.
        let text = format!("{error:#}");
        if text.contains("RECITATION") {
            runtime.release_model_probe(model_id);
        } else {
            runtime.record_chain_failure(model_id, ChainFailure::of_error(error));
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
    use crate::host::{HostLiveSocket, HttpResponse};
    use crate::types::{HostCapabilities, ModelCatalog};

    struct DummyTransport;
    impl HostTransport for DummyTransport {
        fn http_post_json(
            &self,
            _: &str,
            _: &[(String, String)],
            _: &str,
            _: Duration,
            _: &Cancel,
        ) -> Result<HttpResponse> {
            Err(anyhow!("unexpected"))
        }
        fn gemini_generate_stream(
            &self,
            _: &str,
            _: &str,
            _: &Value,
            _: Duration,
            _: &Cancel,
            _: &mut dyn FnMut(&str),
        ) -> Result<String> {
            Err(anyhow!("RECITATION blocked"))
        }
        fn open_live_socket(
            &self,
            _: &str,
            _: &str,
            _: &Cancel,
        ) -> Result<Box<dyn HostLiveSocket>> {
            Err(anyhow!("unused"))
        }
    }

    struct DummyRuntime {
        caps: HostCapabilities,
        catalog: ModelCatalog,
    }
    impl HostRuntime for DummyRuntime {
        fn capabilities(&self) -> &HostCapabilities {
            &self.caps
        }
        fn catalog(&self) -> &ModelCatalog {
            &self.catalog
        }
        fn api_key(&self, provider: &str) -> Option<String> {
            (provider == "google").then(|| "k".to_string())
        }
        fn ui_language(&self) -> String {
            "en".to_string()
        }
        fn log(&self, _: &str) {}
    }

    #[test]
    fn empty_query_is_rejected_without_network() {
        let transport: Arc<dyn HostTransport> = Arc::new(DummyTransport);
        let runtime: Arc<dyn HostRuntime> = Arc::new(DummyRuntime {
            caps: HostCapabilities::default(),
            catalog: ModelCatalog {
                gemini_search_model: "gemini-search".to_string(),
                ..ModelCatalog::default()
            },
        });
        assert!(run(&transport, &runtime, "   ", &Cancel::new()).is_err());
    }

    #[test]
    fn empty_query_is_rejected_and_recitation_skips_cooldown() {
        let transport: Arc<dyn HostTransport> = Arc::new(DummyTransport);
        let runtime: Arc<dyn HostRuntime> = Arc::new(DummyRuntime {
            caps: HostCapabilities::default(),
            catalog: ModelCatalog {
                gemini_search_model: "gemini-search".to_string(),
                ..ModelCatalog::default()
            },
        });
        assert!(run(&transport, &runtime, "   ", &Cancel::new()).is_err());
        assert!(run(&transport, &runtime, "topic", &Cancel::new()).is_err());
        assert!(!runtime.is_model_resting(GEMINI_SEARCH_MODEL_ID));
    }
}
