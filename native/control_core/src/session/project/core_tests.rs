use super::*;
use crate::host::{HostLiveSocket, HttpResponse};
use crate::types::{Area, Control, HostCapabilities, ModelCatalog, PageText, WindowSummary};

struct StubTransport;
impl HostTransport for StubTransport {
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
        Err(anyhow!("unused"))
    }
    fn open_live_socket(&self, _: &str, _: &str, _: &Cancel) -> Result<Box<dyn HostLiveSocket>> {
        Err(anyhow!("unused"))
    }
}

struct StubEyes;
impl HostEyes for StubEyes {
    fn active_screen(&self) -> Result<Screen> {
        Err(anyhow!("unused"))
    }
    fn look(&self, _: Screen, _: Option<(i32, i32)>) -> Result<View> {
        Err(anyhow!("unused"))
    }
    fn glance(&self, _: Screen) -> Result<Vec<u8>> {
        Err(anyhow!("unused"))
    }
    fn picture(&self, _: Screen, _: Option<(i32, i32)>) -> Result<Vec<u8>> {
        Err(anyhow!("unused"))
    }
    fn close_up(&self, _: Screen, _: (i32, i32)) -> Result<(Area, Vec<u8>)> {
        Err(anyhow!("unused"))
    }
    fn crop_picture(&self, _: Screen, _: [f64; 4]) -> Result<Vec<u8>> {
        Err(anyhow!("unused"))
    }
    fn page_text(&self, _: &Cancel) -> Option<PageText> {
        None
    }
    fn front_window(&self) -> Option<WindowSummary> {
        None
    }
    fn open_windows(&self) -> Vec<WindowSummary> {
        Vec::new()
    }
    fn controls(&self, _: Screen) -> Vec<Control> {
        Vec::new()
    }
    fn front_url(&self) -> Option<String> {
        None
    }
    fn cursor_pos(&self) -> Option<(i32, i32)> {
        None
    }
    fn media_summary(&self) -> Option<String> {
        None
    }
}

struct StubStage;
impl HostStage for StubStage {
    fn draw(&self, _: &Value) -> Result<Value> {
        Ok(json!({ "status": "done" }))
    }
    fn clear(&self, _: &[String]) -> Result<()> {
        Ok(())
    }
    fn active_summary(&self) -> Option<String> {
        None
    }
}

struct StubRuntime {
    caps: HostCapabilities,
    catalog: ModelCatalog,
}
impl HostRuntime for StubRuntime {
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
        "en".to_string()
    }
    fn log(&self, _: &str) {}
}

fn input() -> CoreInput {
    let transport: Arc<dyn HostTransport> = Arc::new(StubTransport);
    CoreInput {
        judge: Judge::new(String::new(), Arc::clone(&transport)),
        transport,
        eyes: Arc::new(StubEyes),
        stage: Arc::new(StubStage),
        runtime: Arc::new(StubRuntime {
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
        }),
        goal: "the goal".to_string(),
        added: Vec::new(),
        context: String::new(),
        record: String::new(),
        completed_fingerprints: Vec::new(),
        round: 1,
        max_rounds: 16,
        failures: 0,
        unchanged: 0,
        repeats: 0,
        turn: None,
        rejected_targets: Vec::new(),
        is_proven: false,
        steps: Vec::new(),
        output: None,
        view: None,
        screen: None,
        zoom: None,
        pictures: Vec::new(),
        second_look: false,
        was_corrected: false,
        wait_first: Duration::ZERO,
    }
}

fn quick_choice(next: Next) -> QuickChoice {
    QuickChoice {
        next,
        rejected: None,
    }
}

#[test]
fn the_worker_reads_the_goal_what_was_added_and_every_report() {
    let words = situation(&input());
    assert!(words.starts_with("Goal: the goal\nRound: 1 of 16"));
    assert!(words.ends_with("so far: nothing."));
    let words = situation(&CoreInput {
        added: vec!["one thing more".to_string()],
        context: "what was said".to_string(),
        record: "- read => done".to_string(),
        ..input()
    });
    assert!(words.starts_with("Goal: one thing more\nBefore that the user asked for: the goal"));
    assert!(words.contains("what was said") && words.ends_with("- read => done"));
}

fn unexpected_worker(_: &Cancel) -> Result<String> {
    panic!("a settled or cancelled choice must not start a worker")
}

#[test]
fn conclusive_decision_skips_the_worker() {
    let sure = || Some(quick_choice(Next::Finished("settled".to_string())));
    let decided = settle_or_think(sure, unexpected_worker, &Cancel::default()).unwrap();
    assert!(matches!(
        decided,
        Decided::Settled(choice) if matches!(choice.next, Next::Finished(_))
    ));
}

#[test]
fn without_a_sure_judge_the_thought_counts() {
    let think = |_: &Cancel| Ok("a thought".to_string());
    let decided = settle_or_think(|| None, think, &Cancel::default()).unwrap();
    assert!(matches!(decided, Decided::Thought(thought) if thought == "a thought"));
    let fails = |_: &Cancel| Err(anyhow!("busy"));
    assert!(settle_or_think(|| None, fails, &Cancel::default()).is_err());
}

#[test]
fn a_stop_ends_both_and_nothing_is_done() {
    let cancel = Cancel::default();
    let stops = || {
        cancel.set();
        Some(quick_choice(Next::Finished("too late".to_string())))
    };
    assert!(settle_or_think(stops, unexpected_worker, &cancel).is_err());
    let cancel = Cancel::default();
    let late = |token: &Cancel| {
        token.set();
        Ok("late".into())
    };
    assert!(settle_or_think(|| None, late, &cancel).is_err());
}

#[test]
fn a_withdrawn_round_ends_without_looking_or_asking() {
    let cancel = Cancel::default();
    cancel.set();
    let out = run_round(
        CoreInput {
            wait_first: Duration::from_secs(60),
            ..input()
        },
        &cancel,
    );
    assert!(out.next.is_err() && out.view.is_none());
}
