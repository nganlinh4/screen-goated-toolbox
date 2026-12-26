use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::super::super::meaning::Meaning;
use super::super::Talk;
use super::super::tests::{DummyEyes, DummyOrb, DummyStage};
use crate::host::{
    Cancel, Host, HostEyes, HostHands, HostLiveSocket, HostRuntime, HostTransport, HttpResponse,
    LiveFunctionCall, LivePoll,
};
use crate::session::SessionInputs;
use crate::types::{
    Area, Control, HostCapabilities, Job, ModelCatalog, PageText, Report, Screen, Snapshot,
    Stopped, View, WindowSummary,
};

pub(super) struct RecordingHands(Mutex<Vec<Job>>);
impl RecordingHands {
    pub(super) fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }
    pub(super) fn job_count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}
impl HostHands for RecordingHands {
    fn submit(&self, job: Job) {
        self.0.lock().unwrap().push(job);
    }
    fn next_report(&self) -> Option<Report> {
        None
    }
    fn is_busy(&self) -> bool {
        false
    }
    fn stop(&self, _: Stopped) {}
    fn retire(&self, _: Stopped) {}
    fn begin_task(&self) {}
    fn taken_over(&self) -> Option<Stopped> {
        None
    }
    fn hold(&self, _: bool) {}
    fn note_shown(&self, _: Option<&View>) {}
}

pub(super) struct RecordingRuntime {
    caps: HostCapabilities,
    catalog: ModelCatalog,
    finished: Mutex<Vec<(Option<u64>, String, String)>>,
}
impl RecordingRuntime {
    pub(super) fn new() -> Self {
        Self {
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
            finished: Mutex::new(Vec::new()),
        }
    }
    pub(super) fn events_for(&self, id: u64) -> Vec<(String, String)> {
        self.finished
            .lock()
            .unwrap()
            .iter()
            .filter(|(g, _, _)| *g == Some(id))
            .map(|(_, status, summary)| (status.clone(), summary.clone()))
            .collect()
    }
}
impl HostRuntime for RecordingRuntime {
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
    fn notify_task_finished(&self, goal_id: Option<u64>, status: &str, summary: &str) {
        self.finished
            .lock()
            .unwrap()
            .push((goal_id, status.to_string(), summary.to_string()));
    }
}

#[derive(Default)]
pub(super) struct RecordingLiveSocket {
    pub(super) sent: Vec<String>,
}
impl HostLiveSocket for RecordingLiveSocket {
    fn send_text(&mut self, json: &str) -> Result<()> {
        self.sent.push(json.to_string());
        Ok(())
    }
    fn poll(&mut self, _: Duration) -> Result<LivePoll> {
        Ok(LivePoll::Timeout)
    }
    fn close(&mut self) {}
}

pub(super) struct CapturingTransport {
    requests: Mutex<Vec<String>>,
    hold_first: AtomicBool,
    release_first: Arc<AtomicBool>,
    direct_pause: bool,
}
impl CapturingTransport {
    pub(super) fn new(direct_pause: bool, hold_first: bool) -> (Self, Arc<AtomicBool>) {
        let release = Arc::new(AtomicBool::new(!hold_first));
        (
            Self {
                requests: Mutex::new(Vec::new()),
                hold_first: AtomicBool::new(hold_first),
                release_first: Arc::clone(&release),
                direct_pause,
            },
            release,
        )
    }
    pub(super) fn bodies(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}
impl HostTransport for CapturingTransport {
    fn http_post_json(
        &self,
        _: &str,
        _: &[(String, String)],
        body: &str,
        _: Duration,
        _: &Cancel,
    ) -> Result<HttpResponse> {
        self.requests.lock().unwrap().push(body.to_string());
        if self.hold_first.swap(false, Ordering::SeqCst) {
            let started = Instant::now();
            while !self.release_first.load(Ordering::SeqCst)
                && started.elapsed() < Duration::from_secs(2)
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if self.direct_pause {
            return Ok(HttpResponse {
                status: 200,
                body: json!({
                    "answers": {
                        "action": { "choice": "n005", "confidence": 0.99 },
                        "direction": { "choice": "none", "confidence": 0.99 },
                        "amount": { "choice": "none", "confidence": 0.99 },
                    }
                })
                .to_string(),
            });
        }
        Ok(HttpResponse {
            status: 200,
            body: json!({ "answers": {} }).to_string(),
        })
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
        Err(anyhow!("offline"))
    }
    fn open_live_socket(&self, _: &str, _: &str, _: &Cancel) -> Result<Box<dyn HostLiveSocket>> {
        Err(anyhow!("offline"))
    }
}

pub(super) struct MinimalEyes;
impl HostEyes for MinimalEyes {
    fn active_screen(&self) -> Result<Screen> {
        Ok(Screen {
            area: Area::from_edges(0, 0, 1000, 1000),
            number: 1,
            count: 1,
        })
    }
    fn look(&self, screen: Screen, _: Option<(i32, i32)>) -> Result<View> {
        Ok(View {
            screen,
            snapshot: Snapshot::default(),
            ..View::default()
        })
    }
    fn glance(&self, _: Screen) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn picture(&self, _: Screen, _: Option<(i32, i32)>) -> Result<Vec<u8>> {
        Ok(Vec::new())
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

pub(super) fn make_talk_with(
    transport: Arc<dyn HostTransport>,
    eyes: Arc<dyn HostEyes>,
) -> (Talk, Arc<RecordingRuntime>, Arc<RecordingHands>) {
    let runtime = Arc::new(RecordingRuntime::new());
    let hands = Arc::new(RecordingHands::new());
    let host = Host {
        transport,
        eyes,
        hands: Arc::clone(&hands) as _,
        stage: Arc::new(DummyStage),
        orb_audio: Arc::new(DummyOrb),
        runtime: Arc::clone(&runtime) as _,
    };
    let talk = Talk::new(
        host,
        "test-key".to_string(),
        &SessionInputs::default(),
        Arc::new(Mutex::new(None)),
    );
    (talk, runtime, hands)
}

pub(super) fn make_simple_talk() -> (Talk, Arc<RecordingRuntime>) {
    let (transport, _) = CapturingTransport::new(false, false);
    let (talk, runtime, _) = make_talk_with(Arc::new(transport), Arc::new(DummyEyes));
    (talk, runtime)
}

pub(super) fn accept_goal(talk: &mut Talk, live: &mut RecordingLiveSocket, id: u64, text: &str) {
    talk.begin_typed(live, Some(id), text.into()).unwrap();
    talk.meanings.forget_typed();
    talk.accept_typed(live, text.into(), Meaning::Request)
        .unwrap();
}

pub(super) fn wait_for_typed(talk: &mut Talk, live: &mut RecordingLiveSocket) {
    let started = Instant::now();
    while talk.meanings.pending_text() && started.elapsed() < Duration::from_secs(3) {
        talk.check_typed(live).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !talk.meanings.pending_text(),
        "timed out waiting for typed classification"
    );
}

pub(super) fn wait_for_events(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    runtime: &RecordingRuntime,
    id: u64,
) {
    let started = Instant::now();
    while runtime.events_for(id).is_empty() && started.elapsed() < Duration::from_secs(3) {
        talk.check_stalled(live).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn done_report(call: &str) -> Report {
    Report {
        call: call.to_string(),
        tool: "reflex".into(),
        answer: json!({ "status": "done", "notes": ["ok"] }),
        view: None,
        pictures: Vec::new(),
        resolved_targets: Vec::new(),
        from_url: None,
        to_url: None,
        new_tab: false,
    }
}

pub(super) fn act_call(id: &str, goal: &str) -> LiveFunctionCall {
    LiveFunctionCall {
        id: id.to_string(),
        name: "act".to_string(),
        args: json!({ "goal": goal }),
    }
}
