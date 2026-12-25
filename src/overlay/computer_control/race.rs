//! Several models, one answer: the next model is asked when the one before it
//! fails, stays silent or falls silent, and the first with an answer wins.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};

use super::session;
use crate::api::gemini_generate::{GeminiGenerateRequest, stream_gemini_generate};
use crate::retry_model_chain as chain;

const LOOK_UP_EVERY: Duration = Duration::from_millis(100);
/// An answer that stops growing for this long gets company, as a silent model
/// does. It still wins when it goes on first.
const FALLS_SILENT_AFTER: Duration = Duration::from_secs(8);

pub(super) type Cancel = Arc<AtomicBool>;

/// Asks one model and hands on what is worth showing, as it comes.
pub(super) type Ask = dyn Fn(&str, &Cancel, &mut dyn FnMut(&str)) -> Result<()> + Send + Sync;

static RUNS: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy)]
pub(super) struct Patience {
    /// A silent model gets company from the next one after this long.
    pub head_start: Duration,
    pub longest: Duration,
}

/// What every contestant is asked.
pub(super) struct Question<'a> {
    pub parts: &'a serde_json::Value,
    pub thinking_level: Option<&'a str>,
    /// The form of the answer, when it is not free text.
    pub schema: Option<&'a serde_json::Value>,
    pub longest: Duration,
    /// Names the request in the log.
    pub label: &'a str,
}

/// Ask one model of the catalog, and remember whether it can be relied on.
pub(super) fn ask_model(
    model_id: &str,
    question: &Question,
    cancel: &Cancel,
    on_words: &mut dyn FnMut(&str),
) -> Result<String> {
    if let Some(reason) = chain::claim_model_attempt(model_id) {
        return Err(anyhow!(reason));
    }
    let model = crate::model_config::get_model_by_id(model_id)
        .ok_or_else(|| anyhow!("{model_id} is not in the catalog"))?;
    let started = Instant::now();
    let mut saw_transient_retry = false;
    let mut observe_retry = |_delay: Duration| {
        saw_transient_retry = true;
    };
    let done = stream_gemini_generate(
        GeminiGenerateRequest {
            parts: question.parts.clone(),
            model: &model.full_name,
            api_key: &session::api_key()?,
            streaming: true,
            ui_language: "en",
            cancel_token: &Some(Arc::clone(cancel)),
            error_label: Some(question.label),
            request_timeout: Some(crate::api::client::RequestTimeouts::uniform(
                question.longest,
            )),
            response_schema: question.schema,
            audio_transcription_config: None,
            media_resolution: None,
            enable_google_search: false,
            thinking_level: question.thinking_level,
            retry_observer: Some(&mut observe_retry),
        },
        &mut |words: &str| on_words(words),
    );
    record_attempt_outcome(
        model_id,
        done.is_ok(),
        cancel.load(Ordering::SeqCst),
        saw_transient_retry,
        done.as_ref().err(),
    );
    super::trace::event!(
        "event=model_answer model={model_id} purpose={} ok={} duration_ms={}",
        question.label,
        done.is_ok(),
        started.elapsed().as_millis()
    );
    done
}

fn record_attempt_outcome(
    model_id: &str,
    succeeded: bool,
    cancelled: bool,
    saw_transient_retry: bool,
    error: Option<&anyhow::Error>,
) {
    if succeeded {
        chain::record_model_success(model_id);
    } else if cancelled {
        if saw_transient_retry {
            chain::record_chain_failure(
                model_id,
                &chain::ChainFailure::of_text("HTTP 503 transient provider overload"),
            );
        } else {
            chain::release_model_probe(model_id);
        }
    } else if let Some(error) = error {
        chain::record_chain_failure(model_id, &chain::ChainFailure::of_error(error));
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
pub(super) fn compete(
    models: &[&str],
    patience: Patience,
    cancel: &Cancel,
    ask: Arc<Ask>,
    show: impl FnMut(u64, &str),
) -> Result<()> {
    compete_with_backup(models, &[], patience, cancel, ask, show)
}

/// A rejected request advances through the preferred models immediately.
/// A slow request can keep running alongside a higher-capacity alternative.
pub(super) fn compete_with_backup<'a>(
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
    hold(waiting, patience, FALLS_SILENT_AFTER, cancel, &ask, show)
}

/// Hold the race between the `waiting` models, in their order.
fn hold(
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
        if cancel.load(Ordering::SeqCst) || started.elapsed() > longest {
            super::trace::event!(
                "event=model_stop cancelled={} duration_ms={}",
                cancel.load(Ordering::SeqCst),
                started.elapsed().as_millis()
            );
            running
                .iter()
                .for_each(|(_, _, stop)| stop.store(true, Ordering::SeqCst));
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
        if is_time && let Some(at) = next_in(&waiting, lonely, chain::is_model_resting) {
            let model = waiting.remove(at);
            let (run, stop) = start(model, ask, sender.clone());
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
                // The others stop, and stand by in case this one breaks off.
                let (leading, others): (Vec<_>, Vec<_>) =
                    running.into_iter().partition(|(id, ..)| *id == from);
                running = leading;
                for (at, (_, model, stop)) in others.into_iter().enumerate() {
                    stop.store(true, Ordering::SeqCst);
                    waiting.insert(at, model);
                }
                show(from, &part);
            }
            News::Over(Ok(())) if lead.as_ref().is_some_and(|lead| lead.run == from) => {
                super::trace::event!(
                    "event=model_selected attempt={from} duration_ms={}",
                    started.elapsed().as_millis()
                );
                return Ok(());
            }
            News::Over(result) => {
                super::trace::event!(
                    "event=model_retry attempt={from} empty={} reason={:?} duration_ms={}",
                    result.is_ok(),
                    result.as_ref().err().map(crate::user_failure::failure_kind),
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

/// A model that rests after an overload keeps its turn and is asked when it is
/// back, which can be long before the ones behind it have an answer.
fn next_in(waiting: &[&str], lonely: bool, is_resting: impl Fn(&str) -> bool) -> Option<usize> {
    let ready = waiting.iter().position(|model| !is_resting(model));
    ready.or_else(|| (lonely && !waiting.is_empty()).then_some(0))
}

fn start(model: &str, ask: &Arc<Ask>, sender: Sender<(u64, News)>) -> (u64, Cancel) {
    let id = RUNS.fetch_add(1, Ordering::SeqCst);
    super::trace::event!("event=model_start attempt={id} model={model}");
    let stop = Cancel::default();
    let (model, ask, cancel) = (model.to_string(), Arc::clone(ask), Arc::clone(&stop));
    super::trace::spawn(move || {
        let result = ask(&model, &cancel, &mut |part| {
            let _ = sender.send((id, News::Part(part.to_string())));
        });
        let _ = sender.send((id, News::Over(result)));
    });
    (id, stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(150);

    fn raced(models: &[&str], ask: Arc<Ask>) -> (Result<()>, Vec<(u64, String)>) {
        let mut seen: Vec<(u64, String)> = Vec::new();
        let done = compete(
            models,
            Patience {
                head_start: SOON,
                longest: Duration::from_secs(10),
            },
            &Cancel::default(),
            ask,
            |run, part| match seen.last_mut() {
                Some((last, answer)) if *last == run => answer.push_str(part),
                _ => seen.push((run, part.to_string())),
            },
        );
        (done, seen)
    }

    #[test]
    fn a_silent_model_is_overtaken_and_a_failing_one_replaced() {
        let ask: Arc<Ask> = Arc::new(|model, cancel, say| match model {
            "fails" => Err(anyhow!("no")),
            "silent" => {
                while !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(anyhow!("cancelled"))
            }
            _ => {
                say("one ");
                say("two");
                Ok(())
            }
        });
        let (done, seen) = raced(&["fails", "silent", "answers"], ask);
        done.unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].1, "one two");
    }

    #[test]
    fn an_answer_that_breaks_off_is_started_again_by_the_next_model() {
        let ask: Arc<Ask> = Arc::new(|model, _, say| {
            say("half ");
            if model == "breaks" {
                return Err(anyhow!("connection lost"));
            }
            say("whole");
            Ok(())
        });
        let (done, seen) = raced(&["breaks", "answers"], ask);
        done.unwrap();
        assert_eq!(seen.len(), 2);
        assert_ne!(seen[0].0, seen[1].0);
        assert_eq!(seen[1].1, "half whole");
    }

    #[test]
    fn a_model_that_had_to_stop_is_asked_again_when_the_other_one_breaks_off() {
        let asked = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&asked);
        let ask: Arc<Ask> = Arc::new(move |model, cancel, say| {
            let wait_for = |is_there: &dyn Fn() -> bool| {
                while !is_there() {
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            if model == "breaks" {
                wait_for(&|| count.load(Ordering::SeqCst) > 0);
                say("half");
                return Err(anyhow!("connection lost"));
            }
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                wait_for(&|| cancel.load(Ordering::SeqCst));
                return Err(anyhow!("cancelled"));
            }
            say("whole");
            Ok(())
        });
        let (done, seen) = raced(&["breaks", "answers"], ask);
        done.unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert_eq!(seen.last().unwrap().1, "whole");
    }

    /// The first model says half and falls silent. Says how it goes on.
    fn after_a_silence(first_goes_on: bool) -> (Result<()>, Vec<(u64, String)>) {
        let ask: Arc<Ask> = Arc::new(move |model, cancel, say| {
            if model == "second" {
                while first_goes_on && !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                say("whole");
                return Ok(());
            }
            say("half ");
            let started = Instant::now();
            while !cancel.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
                if first_goes_on && started.elapsed() > Duration::from_millis(600) {
                    say("rest");
                    return Ok(());
                }
            }
            Err(anyhow!("cancelled"))
        });
        let mut seen: Vec<(u64, String)> = Vec::new();
        let patience = Patience {
            head_start: Duration::from_millis(20),
            longest: Duration::from_secs(10),
        };
        let done = hold(
            vec!["first", "second"],
            patience,
            SOON,
            &Cancel::default(),
            &ask,
            |run, part| match seen.last_mut() {
                Some((last, answer)) if *last == run => answer.push_str(part),
                _ => seen.push((run, part.to_string())),
            },
        );
        (done, seen)
    }

    #[test]
    fn an_answer_that_falls_silent_is_overtaken() {
        let (done, seen) = after_a_silence(false);
        done.unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1].1, "whole");
    }

    #[test]
    fn an_answer_that_goes_on_first_still_wins() {
        let (done, seen) = after_a_silence(true);
        done.unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].1, "half rest");
    }

    #[test]
    fn an_empty_answer_is_a_failure() {
        let ask: Arc<Ask> = Arc::new(|_, _, _| Ok(()));
        let (done, seen) = raced(&["talks"], ask);
        assert!(done.unwrap_err().to_string().contains("nothing"));
        assert!(seen.is_empty());
    }

    #[test]
    fn a_resting_model_keeps_its_turn_until_it_is_back() {
        let waiting = ["first", "second"];
        assert_eq!(next_in(&waiting, true, |_| false), Some(0));
        assert_eq!(next_in(&waiting, true, |model| model == "first"), Some(1));
        assert_eq!(next_in(&waiting[..1], false, |_| true), None);
        assert_eq!(
            next_in(&waiting[..1], true, |_| true),
            Some(0),
            "it says why"
        );
        assert_eq!(next_in(&[], true, |_| false), None);
    }

    #[test]
    fn cancelling_after_transient_retry_benches_the_model() {
        let healthy = "test-race-cancelled-healthy";
        assert!(chain::claim_model_attempt(healthy).is_none());
        record_attempt_outcome(healthy, false, true, false, None);
        assert!(chain::claim_model_attempt(healthy).is_none());

        let overloaded = "test-race-cancelled-after-503";
        assert!(chain::claim_model_attempt(overloaded).is_none());
        record_attempt_outcome(overloaded, false, true, true, None);
        assert!(chain::claim_model_attempt(overloaded).is_some());
    }

    #[test]
    fn head_start_advances_through_preferred_models_before_backup() {
        let started = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = Arc::clone(&started);
        let ask: Arc<Ask> = Arc::new(move |model, cancel, say| {
            log.lock().unwrap().push(model.to_string());
            if model == "first" {
                while !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                return Err(anyhow!("cancelled"));
            }
            say(model);
            Ok(())
        });
        let mut answer = String::new();
        compete_with_backup(
            &["first", "second"],
            &["backup"],
            Patience {
                head_start: Duration::from_millis(60),
                longest: Duration::from_secs(5),
            },
            &Cancel::default(),
            ask,
            |_, part| answer.push_str(part),
        )
        .unwrap();
        assert_eq!(answer, "second");
        assert_eq!(*started.lock().unwrap(), vec!["first", "second"]);
    }
}
