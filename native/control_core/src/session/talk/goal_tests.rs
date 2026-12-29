use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::super::meaning::Meaning;
use super::super::project::Told;
use super::super::reflex::DirectAction;
use super::tests::{DummyEyes, DummyOrb, DummyStage};
use super::{ReflexInput, Talk};
use crate::host::{
    Cancel, Host, HostHands, HostLiveSocket, HostRuntime, HostTransport, HttpResponse,
    LiveFunctionCall, LivePoll, LiveServerFrame,
};
use crate::session::SessionInputs;
use crate::types::{HostCapabilities, Job, ModelCatalog, PlaybackAction, Report, Stopped, View};

#[path = "text_tests.rs"]
mod text_tests;

struct RecordingHands(Mutex<Vec<Job>>);
impl RecordingHands {
    fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }
    fn job_count(&self) -> usize {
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

struct StallTransport(Option<[f64; 5]>);
impl HostTransport for StallTransport {
    fn http_post_json(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &str,
        _: Duration,
        _: &Cancel,
    ) -> Result<HttpResponse> {
        let Some(probs) = self.0 else {
            return Err(anyhow!("offline"));
        };
        let mut answers = serde_json::Map::new();
        for (i, p) in probs.iter().enumerate() {
            answers.insert(format!("n{i:03}"), json!({ "noul": p }));
        }
        Ok(HttpResponse {
            status: 200,
            body: json!({ "answers": answers }).to_string(),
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

struct RecordingRuntime {
    key: Option<String>,
    caps: HostCapabilities,
    catalog: ModelCatalog,
    finished: Mutex<Vec<(Option<u64>, String, String)>>,
}
impl RecordingRuntime {
    fn new() -> Self {
        Self {
            key: None,
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
            finished: Mutex::new(Vec::new()),
        }
    }
    fn events(&self) -> Vec<(Option<u64>, String, String)> {
        self.finished.lock().unwrap().clone()
    }
    fn events_for(&self, id: u64) -> Vec<(String, String)> {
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
        self.key.clone()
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
struct RecordingLiveSocket {
    sent: Vec<String>,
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

fn make_talk(probs: Option<[f64; 5]>) -> (Talk, Arc<RecordingRuntime>, Arc<RecordingHands>) {
    let runtime = Arc::new(RecordingRuntime::new());
    let hands = Arc::new(RecordingHands::new());
    let host = Host {
        transport: Arc::new(StallTransport(probs)),
        eyes: Arc::new(DummyEyes),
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

fn act_call(id: &str, goal: &str) -> LiveFunctionCall {
    LiveFunctionCall {
        id: id.to_string(),
        name: "act".to_string(),
        args: json!({ "goal": goal }),
    }
}

fn start_voice_reflex(talk: &mut Talk) {
    talk.run_reflex(
        &DirectAction::Playback {
            action: PlaybackAction::Pause,
        },
        ReflexInput::Voice(vec![1, 2]),
    );
}

fn accept_goal(talk: &mut Talk, live: &mut RecordingLiveSocket, id: u64, text: &str) {
    talk.begin_typed(live, Some(id), text.into()).unwrap();
    talk.meanings.forget_typed();
    talk.accept_typed(live, text.into(), Meaning::Request)
        .unwrap();
}

fn finish_reflex_done(talk: &mut Talk, live: &mut RecordingLiveSocket) {
    let reflex = talk.pending_reflex.take().expect("reflex should be active");
    let report = Report {
        call: String::new(),
        tool: "reflex".into(),
        answer: json!({ "status": "done", "notes": ["ok"] }),
        view: None,
        pictures: Vec::new(),
        resolved_targets: Vec::new(),
        from_url: None,
        to_url: None,
        new_tab: false,
    };
    talk.finish_reflex(live, reflex, report).unwrap();
}

fn finish_project_done(talk: &mut Talk, live: &mut RecordingLiveSocket, call: &str) {
    talk.project.forget();
    let told = Told {
        call: call.to_string(),
        answer: json!({ "status": "done", "result": "completed" }),
        view: None,
    };
    talk.tell_of_project(live, told).unwrap();
}

fn end_turn(talk: &mut Talk, live: &mut RecordingLiveSocket, cancel: &Cancel) {
    let frame = LiveServerFrame {
        turn_complete: true,
        ..LiveServerFrame::default()
    };
    talk.take_frame(live, frame, cancel).unwrap();
}

fn poll_stall(talk: &mut Talk, live: &mut RecordingLiveSocket, runtime: &RecordingRuntime) {
    let before_sent = live.sent.len();
    let before_events = runtime.events().len();
    for _ in 0..200 {
        talk.check_stalled(live).unwrap();
        if live.sent.len() > before_sent || runtime.events().len() > before_events {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn superseded_queued_ui_goal_is_removed_and_never_starts() {
    let (mut talk, runtime, hands) = make_talk(None);
    let mut live = RecordingLiveSocket::default();

    start_voice_reflex(&mut talk);
    assert_eq!(hands.job_count(), 1);
    accept_goal(&mut talk, &mut live, 1, "ui-goal-one");
    talk.take_call(&mut live, act_call("c1", "ui-goal-one"))
        .unwrap();
    assert_eq!(talk.waiting.len(), 1);

    talk.begin_typed(&mut live, Some(2), "ui-goal-two".into())
        .unwrap();
    talk.meanings.forget_typed();
    assert_eq!(
        runtime.events_for(1),
        vec![("stopped".into(), "superseded".into())]
    );
    assert!(talk.waiting.is_empty(), "found {:?}", talk.waiting);

    finish_reflex_done(&mut talk, &mut live);
    talk.pass_on_project(&mut live).unwrap();
    assert!(!talk.project.is_busy());
    assert_eq!(hands.job_count(), 1);

    talk.accept_typed(&mut live, "ui-goal-two".into(), Meaning::Request)
        .unwrap();
    talk.take_call(&mut live, act_call("c2", "ui-goal-two"))
        .unwrap();
    finish_project_done(&mut talk, &mut live, "c2");
    assert_eq!(runtime.events_for(1).len(), 1);
    assert_eq!(runtime.events_for(2), vec![("done".into(), "done".into())]);
}

#[test]
fn superseding_queued_ui_goal_preserves_independent_voice_entries_in_order() {
    let (mut talk, runtime, _) = make_talk(None);
    let mut live = RecordingLiveSocket::default();

    start_voice_reflex(&mut talk);
    talk.take_call(&mut live, act_call("v1", "voice-first"))
        .unwrap();
    accept_goal(&mut talk, &mut live, 1, "ui-queued");
    talk.take_call(&mut live, act_call("u1", "ui-queued"))
        .unwrap();
    talk.take_call(&mut live, act_call("v2", "voice-second"))
        .unwrap();
    assert_eq!(talk.waiting.len(), 3);

    talk.begin_typed(&mut live, Some(2), "ui-replacement".into())
        .unwrap();
    talk.meanings.forget_typed();
    assert_eq!(
        runtime.events_for(1),
        vec![("stopped".into(), "superseded".into())]
    );
    let remaining: Vec<_> = talk.waiting.iter().cloned().collect();
    assert_eq!(
        remaining,
        vec![(None, "voice-first".into()), (None, "voice-second".into())]
    );

    finish_reflex_done(&mut talk, &mut live);
    talk.pass_on_project(&mut live).unwrap();
    assert_eq!(talk.job.as_deref(), Some("voice-first"));
    assert_eq!(talk.running_goal_id, None);
    finish_project_done(&mut talk, &mut live, "");

    talk.pass_on_project(&mut live).unwrap();
    assert_eq!(talk.job.as_deref(), Some("voice-second"));
    assert_eq!(talk.running_goal_id, None);
    finish_project_done(&mut talk, &mut live, "");

    talk.pass_on_project(&mut live).unwrap();
    assert!(!talk.project.is_busy());
    assert_eq!(runtime.events_for(1).len(), 1);
}

#[test]
fn each_accepted_ui_goal_gets_exactly_one_terminal_outcome_across_queue_supersede_and_retire() {
    let (mut talk, runtime, _) = make_talk(None);
    let mut live = RecordingLiveSocket::default();

    start_voice_reflex(&mut talk);
    accept_goal(&mut talk, &mut live, 10, "queued-10");
    talk.take_call(&mut live, act_call("c10", "queued-10"))
        .unwrap();
    accept_goal(&mut talk, &mut live, 11, "queued-11");
    talk.take_call(&mut live, act_call("c11", "queued-11"))
        .unwrap();
    assert!(talk.waiting.iter().all(|(_, text)| text != "queued-10"));

    talk.retire(Stopped::PressedStop);
    talk.retire(Stopped::PressedStop);

    start_voice_reflex(&mut talk);
    accept_goal(&mut talk, &mut live, 12, "queued-12");
    talk.take_call(&mut live, act_call("c12", "queued-12"))
        .unwrap();
    finish_reflex_done(&mut talk, &mut live);
    talk.pass_on_project(&mut live).unwrap();
    assert_eq!(talk.running_goal_id, Some(12));
    finish_project_done(&mut talk, &mut live, "");

    assert_eq!(
        runtime.events_for(10),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(runtime.events_for(11).len(), 1);
    assert_eq!(runtime.events_for(11)[0].0, "stopped");
    assert_eq!(runtime.events_for(12).len(), 1);
    assert_eq!(runtime.events_for(12)[0].0, "done");
}

#[test]
fn tool_free_ui_turn_resolves_immediately_and_next_voice_act_has_no_ui_id() {
    let (mut talk, runtime, _) = make_talk(None);
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    accept_goal(&mut talk, &mut live, 41, "typed-question");
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("short reply.".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    poll_stall(&mut talk, &mut live, &runtime);
    assert_eq!(
        runtime.events_for(41),
        vec![("done".into(), "short reply.".into())]
    );

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            input_transcript: Some("voice command".into()),
            tool_calls: vec![act_call("vc1", "voice-goal")],
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(talk.running_goal_id, None);
    finish_project_done(&mut talk, &mut live, "vc1");

    let events = runtime.events();
    assert_eq!(events.len(), 2);
    assert_eq!((events[0].0, events[0].1.as_str()), (Some(41), "done"));
    assert_eq!((events[1].0, events[1].1.as_str()), (None, "done"));
}

#[test]
fn pending_stall_nudge_keeps_ui_goal_ownership_until_nudged_work_finishes() {
    let call_act_probs = [0.95, 0.05, 0.95, 0.05, 0.1];
    let (mut talk, runtime, _) = make_talk(Some(call_act_probs));
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    accept_goal(&mut talk, &mut live, 42, "typed-action");
    let before = live.sent.len();
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("I will handle that.".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert!(runtime.events_for(42).is_empty());
    poll_stall(&mut talk, &mut live, &runtime);
    assert!(live.sent.len() > before);
    assert!(runtime.events_for(42).is_empty());
    talk.take_call(&mut live, act_call("nc1", "typed-action"))
        .unwrap();
    assert_eq!(talk.running_goal_id, Some(42));
    finish_project_done(&mut talk, &mut live, "nc1");
    end_turn(&mut talk, &mut live, &cancel);
    assert_eq!(runtime.events_for(42).len(), 1);
    assert_eq!(runtime.events_for(42)[0].0, "done");

    accept_goal(&mut talk, &mut live, 43, "typed-second");
    let before = live.sent.len();
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("I will act shortly.".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    poll_stall(&mut talk, &mut live, &runtime);
    assert!(live.sent.len() > before);
    assert!(runtime.events_for(43).is_empty());
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("No action taken.".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(
        runtime.events_for(43),
        vec![("done".into(), "No action taken.".into())]
    );

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            input_transcript: Some("later voice".into()),
            tool_calls: vec![act_call("vc2", "later-voice")],
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(talk.running_goal_id, None);
    finish_project_done(&mut talk, &mut live, "vc2");
    assert_eq!(runtime.events_for(43).len(), 1);
    assert_eq!(runtime.events().last().unwrap().0, None);
}

#[test]
fn follow_up_action_and_delayed_call_preserve_exact_owner_without_leaking() {
    let (mut talk, runtime, _) = make_talk(None);
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    accept_goal(&mut talk, &mut live, 51, "initial-step");
    talk.take_call(&mut live, act_call("c51a", "initial-step"))
        .unwrap();
    talk.take_call(&mut live, act_call("c51b", "follow-up-step"))
        .unwrap();
    assert_eq!(talk.running_goal_id, Some(51));
    finish_project_done(&mut talk, &mut live, "c51b");
    end_turn(&mut talk, &mut live, &cancel);
    assert_eq!(runtime.events_for(51).len(), 1);
    assert_eq!(runtime.events_for(51)[0].0, "done");

    accept_goal(&mut talk, &mut live, 52, "tool-free-turn");
    end_turn(&mut talk, &mut live, &cancel);
    assert_eq!(runtime.events_for(52).len(), 1);
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            input_transcript: Some("new voice turn".into()),
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    talk.take_call(&mut live, act_call("late1", "delayed-act"))
        .unwrap();
    assert_eq!(talk.running_goal_id, None);
    finish_project_done(&mut talk, &mut live, "late1");
    assert_eq!(runtime.events_for(52).len(), 1);
    assert_eq!(runtime.events().last().unwrap().0, None);

    talk.begin_typed(&mut live, Some(53), "routing-goal".into())
        .unwrap();
    talk.meanings.forget_typed();
    talk.take_call(&mut live, act_call("late2", "earlier-voice-act"))
        .unwrap();
    assert_eq!(talk.running_goal_id, None);
    finish_project_done(&mut talk, &mut live, "late2");
    assert!(runtime.events_for(53).is_empty());

    talk.accept_typed(&mut live, "routing-goal".into(), Meaning::Request)
        .unwrap();
    talk.take_call(&mut live, act_call("c53", "routing-goal"))
        .unwrap();
    assert_eq!(talk.running_goal_id, Some(53));
    finish_project_done(&mut talk, &mut live, "c53");
    assert_eq!(runtime.events_for(53).len(), 1);
    assert_eq!(runtime.events_for(53)[0].0, "done");
}

#[test]
fn voice_interruption_during_pending_ui_turn_clears_ui_owner_before_voice_act() {
    let (mut talk, runtime, _) = make_talk(None);
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    accept_goal(&mut talk, &mut live, 44, "waiting-ui-goal");
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            input_transcript: Some("interrupt with voice".into()),
            tool_calls: vec![act_call("vi1", "voice-replacement")],
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(talk.running_goal_id, None);
    finish_project_done(&mut talk, &mut live, "vi1");

    assert_eq!(runtime.events_for(44).len(), 1);
    assert_eq!(runtime.events_for(44)[0].0, "stopped");
    assert_eq!(runtime.events().last().unwrap().0, None);
    assert_eq!(runtime.events().last().unwrap().1, "done");
    end_turn(&mut talk, &mut live, &cancel);

    // Voice turn arriving during an in-flight stall check settles the UI reply as done first.
    accept_goal(&mut talk, &mut live, 45, "stalling-ui-goal");
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("already answered.".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            input_transcript: Some("follow up voice".into()),
            tool_calls: vec![act_call("vi2", "voice-after-stall")],
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(talk.running_goal_id, None);
    assert_eq!(
        runtime.events_for(45),
        vec![("done".into(), "already answered.".into())]
    );
    finish_project_done(&mut talk, &mut live, "vi2");
    assert_eq!(runtime.events().last().unwrap().0, None);
}
