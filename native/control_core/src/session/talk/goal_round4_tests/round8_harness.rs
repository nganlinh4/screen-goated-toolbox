use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::super::super::project::Told;
use super::super::Talk;
use super::super::tests::DummyOrb;
use super::stubs::{MinimalEyes, RecordingHands, act_call};
use crate::ear::RATE;
use crate::host::{
    Cancel, Host, HostLiveSocket, HostRuntime, HostStage, HostTransport, HttpResponse, LivePoll,
    LiveServerFrame,
};
use crate::session::SessionInputs;
use crate::types::{HostCapabilities, ModelCatalog, ModelSpec, Stopped};

pub(super) struct LoopTransport {
    stream_calls: AtomicUsize,
    offline: bool,
}

impl LoopTransport {
    pub(super) fn new(offline: bool) -> Self {
        Self {
            stream_calls: AtomicUsize::new(0),
            offline,
        }
    }

    pub(super) fn stream_calls(&self) -> usize {
        self.stream_calls.load(Ordering::SeqCst)
    }
}

impl HostTransport for LoopTransport {
    fn http_post_json(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &str,
        _: Duration,
        _: &Cancel,
    ) -> Result<HttpResponse> {
        if self.offline {
            return Err(anyhow!("offline"));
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
        self.stream_calls.fetch_add(1, Ordering::SeqCst);
        Ok(json!({ "seen": "finished", "state": "done", "say": "Completed." }).to_string())
    }

    fn open_live_socket(&self, _: &str, _: &str, _: &Cancel) -> Result<Box<dyn HostLiveSocket>> {
        Err(anyhow!("offline"))
    }
}

pub(super) struct EventRuntime {
    caps: HostCapabilities,
    catalog: ModelCatalog,
    finished: Mutex<Vec<(Option<u64>, String, String)>>,
}

impl EventRuntime {
    pub(super) fn new() -> Self {
        let catalog = ModelCatalog {
            working: vec![ModelSpec {
                id: "test".into(),
                api_name: "test-model".into(),
                provider: "google".into(),
            }],
            ..ModelCatalog::default()
        };
        Self {
            caps: HostCapabilities::default(),
            catalog,
            finished: Mutex::new(Vec::new()),
        }
    }

    pub(super) fn events(&self) -> Vec<(Option<u64>, String, String)> {
        self.finished.lock().unwrap().clone()
    }

    pub(super) fn events_for(&self, id: u64) -> Vec<(String, String)> {
        self.finished
            .lock()
            .unwrap()
            .iter()
            .filter(|(g, _, _)| *g == Some(id))
            .map(|(_, s, m)| (s.clone(), m.clone()))
            .collect()
    }
}

impl HostRuntime for EventRuntime {
    fn capabilities(&self) -> &HostCapabilities {
        &self.caps
    }
    fn catalog(&self) -> &ModelCatalog {
        &self.catalog
    }
    fn api_key(&self, _: &str) -> Option<String> {
        Some("test-key".into())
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
pub(super) struct RecordingStage(Mutex<Vec<String>>);

impl RecordingStage {
    pub(super) fn say_count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub(super) fn said(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl HostStage for RecordingStage {
    fn draw(&self, _: &Value) -> Result<Value> {
        Ok(json!({ "status": "ok" }))
    }
    fn clear(&self, _: &[String]) -> Result<()> {
        Ok(())
    }
    fn active_summary(&self) -> Option<String> {
        None
    }
    fn show_say(&self, text: &str) {
        self.0.lock().unwrap().push(text.to_string());
    }
}

pub(super) struct QueuedSocketState {
    sent: Mutex<Vec<String>>,
    incoming: Mutex<VecDeque<LivePoll>>,
    pub(super) gated: Mutex<Option<(u64, LiveServerFrame)>>,
    runtime: Arc<EventRuntime>,
}

impl QueuedSocketState {
    pub(super) fn new(runtime: Arc<EventRuntime>) -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
            incoming: Mutex::new(VecDeque::new()),
            gated: Mutex::new(None),
            runtime,
        }
    }

    pub(super) fn push_frame(&self, frame: LiveServerFrame) {
        self.incoming
            .lock()
            .unwrap()
            .push_back(LivePoll::Frame(Box::new(frame)));
    }

    pub(super) fn stage_after_stop(&self, goal_id: u64, frame: LiveServerFrame) {
        *self.gated.lock().unwrap() = Some((goal_id, frame));
    }

    pub(super) fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }
}

pub(super) struct QueuedLiveSocket(pub(super) Arc<QueuedSocketState>);

impl HostLiveSocket for QueuedLiveSocket {
    fn send_text(&mut self, json: &str) -> Result<()> {
        self.0.sent.lock().unwrap().push(json.to_string());
        Ok(())
    }

    fn poll(&mut self, _: Duration) -> Result<LivePoll> {
        if let Some(poll) = self.0.incoming.lock().unwrap().pop_front() {
            return Ok(poll);
        }
        let gated = {
            let mut slot = self.0.gated.lock().unwrap();
            if let Some((goal_id, _)) = slot.as_ref()
                && !self.0.runtime.events_for(*goal_id).is_empty()
            {
                slot.take().map(|(_, frame)| frame)
            } else {
                None
            }
        };
        if let Some(frame) = gated {
            return Ok(LivePoll::Frame(Box::new(frame)));
        }
        thread::sleep(Duration::from_millis(2));
        Ok(LivePoll::Timeout)
    }

    fn close(&mut self) {}
}

pub(super) struct Rig {
    pub(super) talk: Talk,
    pub(super) runtime: Arc<EventRuntime>,
    pub(super) hands: Arc<RecordingHands>,
    pub(super) stage: Arc<RecordingStage>,
    pub(super) transport: Arc<LoopTransport>,
    pub(super) state: Arc<QueuedSocketState>,
    pub(super) live: QueuedLiveSocket,
}

pub(super) fn make_rig(offline: bool) -> Rig {
    let runtime = Arc::new(EventRuntime::new());
    let hands = Arc::new(RecordingHands::new());
    let stage = Arc::new(RecordingStage::default());
    let transport = Arc::new(LoopTransport::new(offline));
    let host = Host {
        transport: Arc::clone(&transport) as _,
        eyes: Arc::new(MinimalEyes),
        hands: Arc::clone(&hands) as _,
        stage: Arc::clone(&stage) as _,
        orb_audio: Arc::new(DummyOrb),
        runtime: Arc::clone(&runtime) as _,
    };
    let talk = Talk::new(
        host,
        "test-key".into(),
        &SessionInputs::default(),
        Arc::new(Mutex::new(None)),
    );
    let state = Arc::new(QueuedSocketState::new(Arc::clone(&runtime)));
    let live = QueuedLiveSocket(Arc::clone(&state));
    Rig {
        talk,
        runtime,
        hands,
        stage,
        transport,
        state,
        live,
    }
}

pub(super) fn voice_pcm(ms: usize, level: i16) -> Vec<i16> {
    (0..RATE as usize * ms / 1000)
        .map(|i| if i % 2 == 0 { level } else { -level })
        .collect()
}

pub(super) fn tool_response_status(sent: &[String], call_id: &str) -> Option<String> {
    sent.iter()
        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
        .find_map(|value| {
            value["toolResponse"]["functionResponses"]
                .as_array()?
                .iter()
                .find(|r| r["id"].as_str() == Some(call_id))?["response"]["status"]
                .as_str()
                .map(str::to_string)
        })
}

pub(super) fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    cond()
}

pub(super) fn stopped_by_user() -> Vec<(String, String)> {
    vec![("stopped".into(), Stopped::UserSpoke.reason().into())]
}

pub(super) fn frame_act(id: &str, goal: &str, turn_complete: bool) -> LiveServerFrame {
    LiveServerFrame {
        tool_calls: vec![act_call(id, goal)],
        turn_complete,
        ..Default::default()
    }
}

pub(super) fn frame_out(text: &str, turn_complete: bool) -> LiveServerFrame {
    LiveServerFrame {
        output_transcript: Some(text.into()),
        turn_complete,
        ..Default::default()
    }
}

pub(super) fn frame_voice_act(input: &str, id: &str, goal: &str) -> LiveServerFrame {
    LiveServerFrame {
        input_transcript: Some(input.into()),
        tool_calls: vec![act_call(id, goal)],
        turn_complete: true,
        ..Default::default()
    }
}

impl Rig {
    pub(super) fn submit_ui(&mut self, id: u64, text: &str) {
        self.talk
            .begin_typed(&mut self.live, Some(id), text.into())
            .unwrap();
        let ok = wait_until(Duration::from_secs(3), || {
            self.talk.check_typed(&mut self.live).unwrap();
            !self.talk.meanings.pending_text()
        });
        assert!(ok, "timed out waiting for typed classification");
    }

    pub(super) fn frame(&mut self, cancel: &Cancel, frame: LiveServerFrame) {
        self.talk.take_frame(&mut self.live, frame, cancel).unwrap();
    }

    pub(super) fn mic(&mut self, ms: usize, level: i16) {
        self.talk
            .listen(&mut self.live, &voice_pcm(ms, level))
            .unwrap();
    }

    pub(super) fn finish_done(&mut self, call_id: &str) {
        self.talk.project.forget();
        let told = Told {
            call: call_id.into(),
            answer: json!({ "status": "done", "result": "ok" }),
            view: None,
        };
        self.talk.tell_of_project(&mut self.live, told).unwrap();
    }

    pub(super) fn assert_act_cancelled(&self, call_id: &str, goal_id: u64) {
        assert!(
            !self.talk.project.is_busy(),
            "old UI act {call_id} started project"
        );
        assert_eq!(self.hands.job_count(), 0);
        let sent = self.state.sent();
        assert_eq!(
            tool_response_status(&sent, call_id).as_deref(),
            Some("stopped"),
            "missing stopped response for {call_id}: {sent:?}"
        );
        assert_eq!(self.runtime.events_for(goal_id), stopped_by_user());
    }
}
