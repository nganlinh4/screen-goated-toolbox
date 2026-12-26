use super::*;
use crate::host::{HostLiveSocket, HttpResponse, StreamOutcome};
use crate::types::{HostCapabilities, ModelCatalog};
use std::sync::Mutex;

const SOON: Duration = Duration::from_millis(150);

struct TestRuntime {
    caps: HostCapabilities,
    catalog: ModelCatalog,
    failures: Mutex<Vec<String>>,
    released: Mutex<Vec<String>>,
}

impl TestRuntime {
    fn new() -> Self {
        Self {
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
            failures: Mutex::new(Vec::new()),
            released: Mutex::new(Vec::new()),
        }
    }
}

impl HostRuntime for TestRuntime {
    fn capabilities(&self) -> &HostCapabilities {
        &self.caps
    }
    fn catalog(&self) -> &ModelCatalog {
        &self.catalog
    }
    fn api_key(&self, _: &str) -> Option<String> {
        None
    }
    fn ui_language(&self) -> String {
        "en".into()
    }
    fn log(&self, _: &str) {}
    fn record_chain_failure(&self, model_id: &str, failure: ChainFailure) {
        self.failures.lock().unwrap().push(model_id.to_string());
        crate::retry::record_chain_failure(model_id, &failure);
    }
    fn release_model_probe(&self, model_id: &str) {
        self.released.lock().unwrap().push(model_id.to_string());
        crate::retry::release_model_probe(model_id);
    }
}

fn raced(models: &[&str], ask: Arc<Ask>) -> (Result<()>, Vec<(u64, String)>) {
    let runtime = TestRuntime::new();
    let mut seen: Vec<(u64, String)> = Vec::new();
    let done = compete(
        &runtime,
        models,
        Patience {
            head_start: SOON,
            longest: Duration::from_secs(10),
        },
        &Cancel::new(),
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
            while !cancel.is_set() {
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
        let wait_for = |ready: &dyn Fn() -> bool| {
            while !ready() {
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        if model == "breaks" {
            wait_for(&|| count.load(Ordering::SeqCst) > 0);
            say("half");
            return Err(anyhow!("connection lost"));
        }
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            wait_for(&|| cancel.is_set());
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

fn after_a_silence(first_goes_on: bool) -> (Result<()>, Vec<(u64, String)>) {
    let first_spoke = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let first_spoke_ask = Arc::clone(&first_spoke);
    let ask: Arc<Ask> = Arc::new(move |model, cancel, say| {
        if model == "second" {
            while !first_spoke_ask.load(Ordering::SeqCst) && !cancel.is_set() {
                std::thread::sleep(Duration::from_millis(2));
            }
            while first_goes_on && !cancel.is_set() {
                std::thread::sleep(Duration::from_millis(5));
            }
            say("whole");
            return Ok(());
        }
        say("half ");
        let started = Instant::now();
        while !cancel.is_set() {
            std::thread::sleep(Duration::from_millis(5));
            if first_goes_on && started.elapsed() > Duration::from_millis(600) {
                say("rest");
                return Ok(());
            }
        }
        Err(anyhow!("cancelled"))
    });
    let runtime = TestRuntime::new();
    let mut seen: Vec<(u64, String)> = Vec::new();
    let patience = Patience {
        head_start: Duration::from_millis(20),
        longest: Duration::from_secs(10),
    };
    let done = hold(
        &runtime,
        vec!["first", "second"],
        patience,
        SOON,
        &Cancel::new(),
        &ask,
        |run, part| {
            first_spoke.store(true, Ordering::SeqCst);
            match seen.last_mut() {
                Some((last, answer)) if *last == run => answer.push_str(part),
                _ => seen.push((run, part.to_string())),
            }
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
    assert_eq!(next_in(&waiting[..1], true, |_| true), Some(0));
    assert_eq!(next_in(&[], true, |_| false), None);
}

#[test]
fn cancelling_after_transient_retry_benches_the_model() {
    struct RetryingTransport(bool);
    impl HostTransport for RetryingTransport {
        fn http_post_json(
            &self,
            _: &str,
            _: &[(String, String)],
            _: &str,
            _: Duration,
            _: &Cancel,
        ) -> Result<HttpResponse> {
            Err(anyhow!("unused"))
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
            Err(anyhow!("cancelled"))
        }
        fn gemini_generate_stream_with_outcome(
            &self,
            _: &str,
            _: &str,
            _: &Value,
            _: Duration,
            cancel: &Cancel,
            _: &mut dyn FnMut(&str),
        ) -> StreamOutcome {
            cancel.set();
            StreamOutcome {
                result: Err(anyhow!("cancelled")),
                saw_transient_retry: self.0,
            }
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
    let runtime = TestRuntime::new();
    let q = Question {
        parts: &json!([]),
        thinking_level: None,
        schema: None,
        media_resolution: None,
        enable_google_search: false,
        longest: Duration::from_secs(1),
        label: "test",
    };
    let healthy = "test-race-cancelled-healthy";
    let t_clean: Arc<dyn HostTransport> = Arc::new(RetryingTransport(false));
    let _ = ask_model(
        &t_clean,
        &runtime,
        "k",
        (healthy, "m"),
        &q,
        &Cancel::new(),
        &mut |_| {},
    );
    assert!(runtime.claim_model_attempt(healthy).is_ok());
    assert_eq!(*runtime.released.lock().unwrap(), vec![healthy]);

    let overloaded = "test-race-cancelled-after-503";
    let t_retry: Arc<dyn HostTransport> = Arc::new(RetryingTransport(true));
    let _ = ask_model(
        &t_retry,
        &runtime,
        "k",
        (overloaded, "m"),
        &q,
        &Cancel::new(),
        &mut |_| {},
    );
    assert!(runtime.claim_model_attempt(overloaded).is_err());
    assert_eq!(*runtime.failures.lock().unwrap(), vec![overloaded]);
}

#[test]
fn head_start_advances_through_preferred_models_before_backup() {
    let started = Arc::new(std::sync::Mutex::new(Vec::new()));
    let first_entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let log = Arc::clone(&started);
    let entered = Arc::clone(&first_entered);
    let ask: Arc<Ask> = Arc::new(move |model, cancel, say| {
        if model != "first" {
            while !entered.load(Ordering::SeqCst) && !cancel.is_set() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        log.lock().unwrap().push(model.to_string());
        if model == "first" {
            entered.store(true, Ordering::SeqCst);
            while !cancel.is_set() {
                std::thread::sleep(Duration::from_millis(5));
            }
            return Err(anyhow!("cancelled"));
        }
        say(model);
        Ok(())
    });
    let runtime = TestRuntime::new();
    let mut answer = String::new();
    compete_with_backup(
        &runtime,
        &["first", "second"],
        &["backup"],
        Patience {
            head_start: Duration::from_millis(60),
            longest: Duration::from_secs(5),
        },
        &Cancel::new(),
        ask,
        |_, part| answer.push_str(part),
    )
    .unwrap();
    assert_eq!(answer, "second");
    assert_eq!(*started.lock().unwrap(), vec!["first", "second"]);
}
