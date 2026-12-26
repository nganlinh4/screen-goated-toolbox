use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::Value;

use super::Talk;
use super::continuity::Activity;
use super::listening::{Asked, SEARCHING_FOR_WORDS, Utterance, drop_deferred_reaction};
use super::output::decode_pcm16_le;
use crate::host::{
    Cancel, Host, HostEyes, HostHands, HostLiveSocket, HostOrbAudio, HostRuntime, HostStage,
    HostTransport, HttpResponse,
};
use crate::session::SessionInputs;
use crate::session::meaning::Meaning;
use crate::types::{
    Area, Control, ControlSummary, HostCapabilities, Job, ModelCatalog, PageText, Report, Screen,
    Snapshot, Stopped, View, WindowSummary,
};

fn broken_off(ago: Duration) -> Utterance {
    let mut u = Utterance::default();
    u.open = true;
    u.breaks_off = true;
    u.asked = Asked::InPause;
    u.asked_at = Instant::now().checked_sub(ago);
    u
}

#[test]
fn a_broken_off_sentence_gets_time_but_not_forever() {
    assert!(!broken_off(Duration::from_millis(500)).has_waited_enough());
    assert!(broken_off(SEARCHING_FOR_WORDS).has_waited_enough());
}

#[test]
fn nobody_is_cut_off_while_going_on() {
    let mut going_on = broken_off(Duration::from_secs(8));
    going_on.asked = Asked::No;
    assert!(!going_on.has_waited_enough());
}

#[test]
fn stop_on_an_idle_utterance_never_kills_work_it_just_started() {
    let mut idle = Utterance::default();
    idle.open = true;
    idle.had_work = false;
    assert!(!idle.should_retire_on_stop(Meaning::Stop, true));
    let mut interrupting = idle;
    interrupting.had_work = true;
    assert!(interrupting.should_retire_on_stop(Meaning::Stop, true));
    assert!(!interrupting.should_retire_on_stop(Meaning::Request, true));
}

#[test]
fn active_conversation_or_truncated_speech_is_not_ignored_as_not_for_us() {
    let mut short_idle = Utterance::default();
    short_idle.was_idle = true;
    assert!(short_idle.may_ignore_not_for_us(true, false));
    assert!(!short_idle.may_ignore_not_for_us(true, true));
    assert!(!short_idle.may_ignore_not_for_us(false, false));

    let mut long_utterance = short_idle;
    long_utterance.truncated = true;
    assert!(!long_utterance.may_ignore_not_for_us(true, false));
    assert!(drop_deferred_reaction(true));
    assert!(!drop_deferred_reaction(false));
}

#[test]
fn a_follow_up_is_over_once_work_is_idle() {
    let mut activity = Activity::default();
    activity.follow_up = true;
    activity.track("c1", "act");
    activity.clear_follow_up_if_idle(false);
    assert!(activity.follow_up);
    assert!(activity.finish("c1"));
    activity.clear_follow_up_if_idle(false);
    assert!(!activity.follow_up);
}

#[test]
fn pcm16_decodes_little_endian() {
    assert_eq!(
        decode_pcm16_le(&[0x01, 0x00, 0xFF, 0xFF, 0x7F]),
        vec![1, -1]
    );
}

struct RecordingHands {
    shown: Mutex<Vec<Option<View>>>,
}

impl HostHands for RecordingHands {
    fn submit(&self, _: Job) {}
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
    fn note_shown(&self, view: Option<&View>) {
        self.shown.lock().unwrap().push(view.cloned());
    }
}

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
        Err(anyhow!("offline"))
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

pub(super) struct DummyEyes;
impl HostEyes for DummyEyes {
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

pub(super) struct DummyStage;
impl HostStage for DummyStage {
    fn draw(&self, _: &Value) -> Result<Value> {
        Ok(serde_json::json!({ "status": "done" }))
    }
    fn clear(&self, _: &[String]) -> Result<()> {
        Ok(())
    }
    fn active_summary(&self) -> Option<String> {
        None
    }
}

pub(super) struct DummyOrb;
impl HostOrbAudio for DummyOrb {
    fn set_orb_state(&self, _: &str, _: Option<&str>) {}
    fn play_pcm(&self, _: &[i16], _: u32) {}
    fn stop_playback(&self) {}
    fn playback_loudness(&self) -> Option<f64> {
        None
    }
    fn take_mic_pcm(&self) -> Vec<i16> {
        Vec::new()
    }
    fn set_mic_enabled(&self, _: bool) {}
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
    fn api_key(&self, _: &str) -> Option<String> {
        None
    }
    fn ui_language(&self) -> String {
        "en".to_string()
    }
    fn log(&self, _: &str) {}
}

#[test]
fn now_shown_forwards_exact_view_to_host_hands() {
    let hands = Arc::new(RecordingHands {
        shown: Mutex::new(Vec::new()),
    });
    let host = Host {
        transport: Arc::new(DummyTransport),
        eyes: Arc::new(DummyEyes),
        hands: Arc::clone(&hands) as _,
        stage: Arc::new(DummyStage),
        orb_audio: Arc::new(DummyOrb),
        runtime: Arc::new(DummyRuntime {
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
        }),
    };
    let shown = Arc::new(Mutex::new(None));
    let talk = Talk::new(
        host,
        String::new(),
        &SessionInputs::default(),
        Arc::clone(&shown),
    );
    let view = View {
        screen: Screen {
            area: Area {
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
            },
            number: 2,
            count: 2,
        },
        front_id: 99,
        front_title: "Planner View".to_string(),
        jpeg: vec![1, 2, 3, 4],
        notes: "notes".to_string(),
        glance: vec![5, 6],
        snapshot: Snapshot {
            controls: vec![ControlSummary {
                id: 7,
                kind: "button".to_string(),
                name: "Submit".to_string(),
                ..ControlSummary::default()
            }],
            ..Snapshot::default()
        },
    };

    talk.now_shown(&view);

    let recorded = hands.shown.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].as_ref(), Some(&view));
    let core_shown = shown.lock().unwrap().clone().expect("core shown updated");
    assert_eq!(core_shown.screen, view.screen);
    assert_eq!(core_shown.controls, view.snapshot.controls);
}

struct RecordingRuntime {
    caps: HostCapabilities,
    catalog: ModelCatalog,
    finished: Mutex<Vec<(Option<u64>, String, String)>>,
}

impl RecordingRuntime {
    fn new() -> Self {
        Self {
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
            finished: Mutex::new(Vec::new()),
        }
    }

    fn events(&self) -> Vec<(Option<u64>, String, String)> {
        self.finished.lock().unwrap().clone()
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

struct NoopLiveSocket;
impl HostLiveSocket for NoopLiveSocket {
    fn send_text(&mut self, _: &str) -> Result<()> {
        Ok(())
    }
    fn poll(&mut self, _: Duration) -> Result<crate::host::LivePoll> {
        Ok(crate::host::LivePoll::Timeout)
    }
    fn close(&mut self) {}
}

fn make_talk_with_runtime(runtime: Arc<RecordingRuntime>) -> Talk {
    let host = Host {
        transport: Arc::new(DummyTransport),
        eyes: Arc::new(DummyEyes),
        hands: Arc::new(RecordingHands {
            shown: Mutex::new(Vec::new()),
        }),
        stage: Arc::new(DummyStage),
        orb_audio: Arc::new(DummyOrb),
        runtime,
    };
    Talk::new(
        host,
        String::new(),
        &SessionInputs::default(),
        Arc::new(Mutex::new(None)),
    )
}

#[test]
fn goal_ids_correlate_across_supersede_retire_completion_and_voice_turns() {
    use super::super::project::Told;
    use super::super::reflex::DirectAction;
    use super::ReflexInput;
    use serde_json::json;

    let runtime = Arc::new(RecordingRuntime::new());
    let mut talk = make_talk_with_runtime(Arc::clone(&runtime));
    let mut live = NoopLiveSocket;

    // 1. Goal 1 binds and starts; Goal 2 supersedes Goal 1 exactly once.
    talk.begin_typed(&mut live, Some(1), "first".into())
        .unwrap();
    let id = talk.take_pending_goal_id();
    talk.start_core_with_goal("call-1".into(), "first".into(), id);
    talk.begin_typed(&mut live, Some(2), "second".into())
        .unwrap();
    assert_eq!(
        runtime.events(),
        vec![(Some(1), "stopped".to_string(), "superseded".to_string())]
    );

    // Late retire/finish of superseded Goal 1 must NOT emit a spurious event or touch Goal 2.
    talk.project.forget();
    talk.tell_of_project(
        &mut live,
        Told {
            call: "call-1".into(),
            answer: json!({ "status": "stopped", "because": "old" }),
            view: None,
        },
    )
    .unwrap();
    assert_eq!(runtime.events().len(), 1);
    assert_eq!(
        talk.pending_goal.map(super::continuity::PendingGoal::id),
        Some(2)
    );

    // Goal 2 binds and completes once with its own goal_id.
    let id = talk.take_pending_goal_id();
    talk.start_core_with_goal("call-2".into(), "second".into(), id);
    talk.project.forget();
    talk.tell_of_project(
        &mut live,
        Told {
            call: "call-2".into(),
            answer: json!({ "status": "done", "result": "finished" }),
            view: None,
        },
    )
    .unwrap();
    assert_eq!(
        runtime.events()[1].0,
        Some(2),
        "Goal 2 completion must carry goal_id 2"
    );
    assert_eq!(runtime.events()[1].1, "done");

    // 2. Voice reflex carries goal_id = None and never consumes a pending UI goal.
    talk.begin_typed(&mut live, Some(3), "third".into())
        .unwrap();
    talk.run_reflex(
        &DirectAction::Playback {
            action: crate::types::PlaybackAction::Pause,
        },
        ReflexInput::Voice(vec![1, 2]),
    );
    let voice_reflex = talk.pending_reflex.take().expect("voice reflex queued");
    talk.finish_reflex(
        &mut live,
        voice_reflex,
        Report {
            call: String::new(),
            tool: "reflex".into(),
            answer: json!({ "status": "done", "notes": ["paused"] }),
            view: None,
            pictures: Vec::new(),
            resolved_targets: Vec::new(),
            from_url: None,
            to_url: None,
            new_tab: false,
        },
    )
    .unwrap();
    assert_eq!(runtime.events()[2].0, None);
    assert_eq!(
        talk.pending_goal.map(super::continuity::PendingGoal::id),
        Some(3)
    );

    // 3. Explicit retire notifies pending Goal 3 once; repeated retire emits nothing.
    talk.retire(Stopped::PressedStop);
    talk.retire(Stopped::PressedStop);
    assert_eq!(runtime.events().len(), 4);
    assert_eq!(runtime.events()[3].0, Some(3));
    assert_eq!(runtime.events()[3].1, "stopped");
}

#[test]
fn redirecting_typed_goal_preserves_its_own_pending_id_through_steer() {
    let runtime = Arc::new(RecordingRuntime::new());
    let mut talk = make_talk_with_runtime(Arc::clone(&runtime));
    let mut live = NoopLiveSocket;

    talk.begin_typed(&mut live, Some(10), "old task".into())
        .unwrap();
    let id = talk.take_pending_goal_id();
    talk.start_core_with_goal("call-10".into(), "old task".into(), id);
    talk.begin_typed(&mut live, Some(11), "new task".into())
        .unwrap();
    assert_eq!(
        runtime.events(),
        vec![(Some(10), "stopped".to_string(), "superseded".to_string())]
    );

    talk.accept_typed(&mut live, "new task".into(), Meaning::Stop)
        .unwrap();
    // Redirecting retire must not prematurely retire Goal 11 or emit a duplicate for Goal 10.
    assert_eq!(runtime.events().len(), 1);
    assert_eq!(
        talk.pending_goal.map(super::continuity::PendingGoal::id),
        Some(11)
    );
}
