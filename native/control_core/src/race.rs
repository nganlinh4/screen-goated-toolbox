//! Several models, one answer: the next model is asked when the one before it
//! fails, stays silent or falls silent, and the first with an answer wins.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::host::{Cancel, HostRuntime, HostTransport};
use crate::retry::{ChainFailure, failure_kind};
use crate::{trace, trace_event};

const LOOK_UP_EVERY: Duration = Duration::from_millis(100);
/// An answer that stops growing for this long gets company, as a silent model
/// does. It still wins when it goes on first.
const FALLS_SILENT_AFTER: Duration = Duration::from_secs(8);

/// Asks one model and hands on what is worth showing, as it comes.
pub type Ask = dyn Fn(&str, &Cancel, &mut dyn FnMut(&str)) -> Result<()> + Send + Sync;

static RUNS: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// A silent model gets company from the next one after this long.
    pub head_start: Duration,
    /// Hard wall-clock deadline across the whole race.
    pub longest: Duration,
}

/// What every contestant is asked.
pub struct Question<'a> {
    pub parts: &'a Value,
    pub thinking_level: Option<&'a str>,
    /// The form of the answer, when it is not free text.
    pub schema: Option<&'a Value>,
    pub media_resolution: Option<&'a str>,
    pub enable_google_search: bool,
    pub longest: Duration,
    /// Names the request in the log.
    pub label: &'a str,
}

/// Build a Gemini `generateContent` request payload from a [`Question`].
pub fn build_generate_request(question: &Question<'_>) -> Value {
    let mut generation_config = serde_json::Map::new();
    if let Some(schema) = question.schema {
        generation_config.insert("responseMimeType".to_string(), json!("application/json"));
        generation_config.insert("responseSchema".to_string(), schema.clone());
    }
    if let Some(level) = question.thinking_level {
        generation_config.insert(
            "thinkingConfig".to_string(),
            json!({ "thinkingLevel": level }),
        );
    }
    if let Some(res) = question.media_resolution {
        generation_config.insert("mediaResolution".to_string(), json!(res));
    }
    let mut body = json!({
        "contents": [{ "role": "user", "parts": question.parts }],
    });
    if !generation_config.is_empty() {
        body["generationConfig"] = Value::Object(generation_config);
    }
    if question.enable_google_search {
        body["tools"] = json!([{ "googleSearch": {} }]);
    }
    body
}

/// Ask one model of the catalog, and remember whether it can be relied on.
pub fn ask_model(
    transport: &Arc<dyn HostTransport>,
    runtime: &dyn HostRuntime,
    api_key: &str,
    (model_id, api_model): (&str, &str),
    question: &Question<'_>,
    cancel: &Cancel,
    on_words: &mut dyn FnMut(&str),
) -> Result<String> {
    if let Err(reason) = runtime.claim_model_attempt(model_id) {
        return Err(anyhow!(reason));
    }
    let started = Instant::now();
    let request_json = build_generate_request(question);
    let outcome = transport.gemini_generate_stream_with_outcome(
        api_model,
        api_key,
        &request_json,
        question.longest,
        cancel,
        on_words,
    );
    record_attempt_outcome(
        runtime,
        model_id,
        outcome.result.is_ok(),
        cancel.is_set(),
        outcome.saw_transient_retry,
        outcome.result.as_ref().err(),
    );
    trace_event!(
        "event=model_answer model={model_id} purpose={} ok={} duration_ms={} cancelled={} transient_retry={}",
        question.label,
        outcome.result.is_ok(),
        started.elapsed().as_millis(),
        cancel.is_set(),
        outcome.saw_transient_retry
    );
    outcome.result
}

/// Record attempt health in the host's cooldown registry.
pub fn record_attempt_outcome(
    runtime: &dyn HostRuntime,
    model_id: &str,
    succeeded: bool,
    cancelled: bool,
    saw_transient_retry: bool,
    error: Option<&anyhow::Error>,
) {
    if succeeded {
        runtime.record_model_success(model_id);
    } else if cancelled {
        if saw_transient_retry {
            runtime.record_chain_failure(
                model_id,
                ChainFailure::of_text("HTTP 503 transient provider overload"),
            );
        } else {
            runtime.release_model_probe(model_id);
        }
    } else if let Some(error) = error {
        runtime.record_chain_failure(model_id, ChainFailure::of_error(error));
    }
}

enum News {
    Part(String),
    Over(Result<()>),
}

/// The run whose answer is being shown.
struct Lead {
    run: u64,
    heard: Instant,
}

/// Let models answer until one finishes. The first one with something to show
/// goes on alone; if it breaks off, the next one starts afresh.
pub fn compete(
    runtime: &dyn HostRuntime,
    models: &[&str],
    patience: Patience,
    cancel: &Cancel,
    ask: Arc<Ask>,
    show: impl FnMut(u64, &str),
) -> Result<()> {
    compete_with_backup(runtime, models, &[], patience, cancel, ask, show)
}

/// A rejected request advances through the preferred models immediately.
/// A slow request can keep running alongside a higher-capacity alternative.
pub fn compete_with_backup<'a>(
    runtime: &dyn HostRuntime,
    models: &[&'a str],
    backup: &[&'a str],
    patience: Patience,
    cancel: &Cancel,
    ask: Arc<Ask>,
    show: impl FnMut(u64, &str),
) -> Result<()> {
    let mut waiting = Vec::new();
    for &model in models.iter().chain(backup) {
        if !waiting.contains(&model) {
            waiting.push(model);
        }
    }
    hold(
        runtime,
        waiting,
        patience,
        FALLS_SILENT_AFTER,
        cancel,
        &ask,
        show,
    )
}

/// Run the race loop over `waiting` models with explicit stall threshold.
pub fn hold(
    runtime: &dyn HostRuntime,
    mut waiting: Vec<&str>,
    Patience {
        head_start,
        longest,
    }: Patience,
    falls_silent_after: Duration,
    cancel: &Cancel,
    ask: &Arc<Ask>,
    mut show: impl FnMut(u64, &str),
) -> Result<()> {
    let (sender, news) = channel::<(u64, News)>();
    let mut running: Vec<(u64, &str, Cancel)> = Vec::new();
    let mut lead: Option<Lead> = None;
    let mut reason = anyhow!("no model to ask");
    let started = Instant::now();
    let mut last_start = started;
    loop {
        if cancel.is_set() || started.elapsed() > longest {
            trace_event!(
                "event=model_stop cancelled={} duration_ms={}",
                cancel.is_set(),
                started.elapsed().as_millis()
            );
            for (_, _, stop) in &running {
                stop.set();
            }
            return Err(anyhow!("stopped before the answer was finished"));
        }
        let lonely = running.is_empty();
        if lonely && waiting.is_empty() {
            return Err(reason);
        }
        let goes_on = lead
            .as_ref()
            .is_some_and(|lead| lead.heard.elapsed() < falls_silent_after);
        let is_time = !goes_on && (lonely || last_start.elapsed() >= head_start);
        if is_time
            && let Some(at) = next_in(&waiting, lonely, |model| runtime.is_model_resting(model))
        {
            let model = waiting.remove(at);
            let (run, stop) = start(model, ask, cancel, sender.clone());
            running.push((run, model, stop));
            last_start = Instant::now();
        }
        let (from, what) = match news.recv_timeout(LOOK_UP_EVERY) {
            Ok(news) => news,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err(reason),
        };
        if !running.iter().any(|(id, ..)| *id == from) {
            continue;
        }
        match what {
            News::Part(part) => {
                lead = Some(Lead {
                    run: from,
                    heard: Instant::now(),
                });
                let (leading, others): (Vec<_>, Vec<_>) =
                    running.into_iter().partition(|(id, ..)| *id == from);
                running = leading;
                for (at, (_, model, stop)) in others.into_iter().enumerate() {
                    stop.set();
                    waiting.insert(at, model);
                }
                show(from, &part);
            }
            News::Over(Ok(())) if lead.as_ref().is_some_and(|lead| lead.run == from) => {
                trace_event!(
                    "event=model_selected attempt={from} duration_ms={}",
                    started.elapsed().as_millis()
                );
                return Ok(());
            }
            News::Over(result) => {
                trace_event!(
                    "event=model_retry attempt={from} empty={} reason={:?} duration_ms={}",
                    result.is_ok(),
                    result.as_ref().err().map(failure_kind),
                    started.elapsed().as_millis()
                );
                reason = result
                    .err()
                    .unwrap_or_else(|| anyhow!("the answer had nothing in it"));
                running.retain(|(id, ..)| *id != from);
                lead = lead.filter(|lead| lead.run != from);
            }
        }
    }
}

/// Choose the next non-resting model, or fall back to index 0 when nothing is running.
pub fn next_in(waiting: &[&str], lonely: bool, is_resting: impl Fn(&str) -> bool) -> Option<usize> {
    let ready = waiting.iter().position(|model| !is_resting(model));
    ready.or_else(|| (lonely && !waiting.is_empty()).then_some(0))
}

fn start(
    model: &str,
    ask: &Arc<Ask>,
    parent_cancel: &Cancel,
    sender: Sender<(u64, News)>,
) -> (u64, Cancel) {
    let id = RUNS.fetch_add(1, Ordering::SeqCst);
    trace_event!("event=model_start attempt={id} model={model}");
    let stop = parent_cancel.child();
    let (model, ask, cancel) = (model.to_string(), Arc::clone(ask), stop.clone());
    trace::spawn(move || {
        let result = ask(&model, &cancel, &mut |part| {
            let _ = sender.send((id, News::Part(part.to_string())));
        });
        let _ = sender.send((id, News::Over(result)));
    });
    (id, stop)
}

#[cfg(test)]
#[path = "race_tests.rs"]
mod tests;
