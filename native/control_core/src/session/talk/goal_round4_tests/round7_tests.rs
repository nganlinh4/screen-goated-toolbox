use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::super::super::project::Told;
use super::super::Talk;
use super::super::continuity::PendingGoal;
use super::super::tests::{DummyEyes, DummyOrb, DummyStage};
use super::stubs::{
    RecordingHands, RecordingLiveSocket, RecordingRuntime, act_call, make_simple_talk,
    wait_for_events, wait_for_typed,
};
use crate::ear::RATE;
use crate::host::{Cancel, Host, HostLiveSocket, HostTransport, HttpResponse, LiveServerFrame};
use crate::session::SessionInputs;
use crate::types::Stopped;

struct OfflineJudgeTransport;
impl HostTransport for OfflineJudgeTransport {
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

fn make_offline_talk() -> (Talk, Arc<RecordingRuntime>) {
    let runtime = Arc::new(RecordingRuntime::new());
    let host = Host {
        transport: Arc::new(OfflineJudgeTransport),
        eyes: Arc::new(DummyEyes),
        hands: Arc::new(RecordingHands::new()),
        stage: Arc::new(DummyStage),
        orb_audio: Arc::new(DummyOrb),
        runtime: Arc::clone(&runtime) as _,
    };
    let talk = Talk::new(
        host,
        "test-key".into(),
        &SessionInputs::default(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    (talk, runtime)
}

fn voice_pcm(ms: usize, level: i16) -> Vec<i16> {
    (0..RATE as usize * ms / 1000)
        .map(|i| if i % 2 == 0 { level } else { -level })
        .collect()
}

fn send_frame(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    cancel: &Cancel,
    frame: LiveServerFrame,
) {
    talk.take_frame(live, frame, cancel).unwrap();
}

fn submit_ui(talk: &mut Talk, live: &mut RecordingLiveSocket, id: u64, text: &str) {
    talk.begin_typed(live, Some(id), text.into()).unwrap();
    wait_for_typed(talk, live);
}

fn voice_awaiting_reply(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    cancel: &Cancel,
    input: &str,
) {
    send_frame(
        talk,
        live,
        cancel,
        LiveServerFrame {
            input_transcript: Some(input.into()),
            ..Default::default()
        },
    );
    assert!(talk.owes_reply.is_some());
    assert!(!talk.replying);
    assert!(talk.said.is_empty());
}

fn voice_partial(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    cancel: &Cancel,
    input: &str,
    partial: &str,
) {
    voice_awaiting_reply(talk, live, cancel, input);
    send_frame(
        talk,
        live,
        cancel,
        LiveServerFrame {
            output_transcript: Some(partial.into()),
            ..Default::default()
        },
    );
}

fn tool_response_status(sent: &[String], call_id: &str) -> Option<String> {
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

fn assert_ui_settles_once(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    runtime: &RecordingRuntime,
    cancel: &Cancel,
    goal_id: u64,
    answer: &str,
) {
    send_frame(
        talk,
        live,
        cancel,
        LiveServerFrame {
            output_transcript: Some(answer.into()),
            turn_complete: true,
            ..Default::default()
        },
    );
    wait_for_events(talk, live, runtime, goal_id);
    assert_eq!(
        runtime.events_for(goal_id),
        vec![("done".into(), answer.into())]
    );
}

#[test]
fn round7_probe1_voice_before_first_reply_act_cancels_stale_and_preserves_ui_goal() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    voice_awaiting_reply(&mut talk, &mut live, &cancel, "voice input");
    submit_ui(&mut talk, &mut live, 71, "ui goal");
    send_frame(
        &mut talk,
        &mut live,
        &cancel,
        LiveServerFrame {
            tool_calls: vec![act_call("stale-voice-act", "stale voice action")],
            turn_complete: true,
            ..Default::default()
        },
    );
    assert!(
        !talk.project.is_busy(),
        "stale voice act started project with running_goal_id={:?}",
        talk.running_goal_id
    );
    assert_eq!(talk.running_goal_id, None);
    assert_eq!(
        tool_response_status(&live.sent, "stale-voice-act").as_deref(),
        Some("stopped"),
        "stale voice act call received no cancellation answer: {:?}",
        live.sent
    );
    assert!(runtime.events_for(71).is_empty());
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(71)));
    assert_ui_settles_once(&mut talk, &mut live, &runtime, &cancel, 71, "ui answer");
}

#[test]
fn round7_probe2_voice_before_first_reply_output_preserves_ui_goal() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    voice_awaiting_reply(&mut talk, &mut live, &cancel, "voice input");
    submit_ui(&mut talk, &mut live, 71, "ui goal");
    send_frame(
        &mut talk,
        &mut live,
        &cancel,
        LiveServerFrame {
            output_transcript: Some("voice answer".into()),
            turn_complete: true,
            ..Default::default()
        },
    );
    wait_for_events(&mut talk, &mut live, &runtime, 71);
    assert!(
        runtime.events_for(71).is_empty(),
        "stale voice output settled UI goal 71: {:?}",
        runtime.events_for(71)
    );
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(71)));
    assert_ui_settles_once(&mut talk, &mut live, &runtime, &cancel, 71, "ui answer");
}

#[test]
fn round7_probe3_voice_before_first_reply_interrupted_preserves_ui_goal() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    voice_awaiting_reply(&mut talk, &mut live, &cancel, "voice input");
    submit_ui(&mut talk, &mut live, 71, "ui goal");
    send_frame(
        &mut talk,
        &mut live,
        &cancel,
        LiveServerFrame {
            interrupted: true,
            turn_complete: true,
            ..Default::default()
        },
    );
    assert!(
        runtime.events_for(71).is_empty(),
        "stale voice interruption settled UI goal 71: {:?}",
        runtime.events_for(71)
    );
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(71)));
    assert_ui_settles_once(&mut talk, &mut live, &runtime, &cancel, 71, "ui answer");
}

#[test]
fn round7_probe4_delayed_input_transcript_without_mic_speech_preserves_ui_goal() {
    let cancel = Cancel::new();

    // Case 1: partial reply + one known stale turn, delayed transcript arrives with turn_complete.
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    voice_partial(&mut talk, &mut live, &cancel, "voice input", "partial");
    submit_ui(&mut talk, &mut live, 71, "ui goal");
    assert_eq!(talk.stale_replies_awaiting_complete, 1);
    send_frame(
        &mut talk,
        &mut live,
        &cancel,
        LiveServerFrame {
            input_transcript: Some("delayed voice tail".into()),
            turn_complete: true,
            ..Default::default()
        },
    );
    assert!(
        runtime.events_for(71).is_empty(),
        "delayed input_transcript stopped UI goal 71: {:?}",
        runtime.events_for(71)
    );
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(71)));
    assert!(talk.heard.is_empty(), "heard={:?}", talk.heard);
    assert_ui_settles_once(&mut talk, &mut live, &runtime, &cancel, 71, "ui answer");

    // Case 2: voice turn before first reply, delayed transcript arrives before stale turn_complete.
    let (mut wt, wr) = make_simple_talk();
    let mut wl = RecordingLiveSocket::default();
    voice_awaiting_reply(&mut wt, &mut wl, &cancel, "voice start");
    submit_ui(&mut wt, &mut wl, 72, "ui goal");
    assert_eq!(wt.stale_replies_awaiting_complete, 1);
    send_frame(
        &mut wt,
        &mut wl,
        &cancel,
        LiveServerFrame {
            input_transcript: Some("delayed voice fragment".into()),
            ..Default::default()
        },
    );
    send_frame(
        &mut wt,
        &mut wl,
        &cancel,
        LiveServerFrame {
            turn_complete: true,
            ..Default::default()
        },
    );
    assert!(wr.events_for(72).is_empty());
    assert_eq!(wt.pending_goal, Some(PendingGoal::Active(72)));
    assert_ui_settles_once(&mut wt, &mut wl, &wr, &cancel, 72, "ui answer");
}

#[test]
fn round7_control_a_completed_voice_turn_then_ui_goal_settles_cleanly() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    send_frame(
        &mut talk,
        &mut live,
        &cancel,
        LiveServerFrame {
            input_transcript: Some("finished voice".into()),
            output_transcript: Some("voice done".into()),
            turn_complete: true,
            ..Default::default()
        },
    );
    submit_ui(&mut talk, &mut live, 73, "fresh ui goal");
    assert_eq!(talk.stale_replies_awaiting_complete, 0);
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(73)));
    assert_ui_settles_once(&mut talk, &mut live, &runtime, &cancel, 73, "ui done");
}

#[test]
fn round7_control_b_new_mic_speech_stops_ui_goal_as_user_spoke() {
    let cancel = Cancel::new();
    let stopped_by_voice = vec![("stopped".into(), Stopped::UserSpoke.reason().into())];

    // Direct mic speech while a stale turn drains stops goal 71 and lets its transcript through.
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    voice_partial(&mut talk, &mut live, &cancel, "voice input", "partial");
    submit_ui(&mut talk, &mut live, 71, "ui goal");
    assert_eq!(talk.stale_replies_awaiting_complete, 1);
    talk.listen(&mut live, &voice_pcm(420, 1_500)).unwrap();
    assert_eq!(runtime.events_for(71), stopped_by_voice);
    send_frame(
        &mut talk,
        &mut live,
        &cancel,
        LiveServerFrame {
            input_transcript: Some("new mic speech".into()),
            ..Default::default()
        },
    );
    assert!(talk.heard.contains("new mic speech"), "{:?}", talk.heard);
    send_frame(
        &mut talk,
        &mut live,
        &cancel,
        LiveServerFrame {
            turn_complete: true,
            ..Default::default()
        },
    );
    assert_eq!(talk.stale_replies_awaiting_complete, 0);

    // Deferred mic speech (aside path via recent ambient talk) also stops goal 74 once settled.
    let (mut at, ar) = make_offline_talk();
    let mut al = RecordingLiveSocket::default();
    voice_partial(&mut at, &mut al, &cancel, "voice input", "partial");
    submit_ui(&mut at, &mut al, 74, "ui goal");
    at.others_talked = Some(Instant::now());
    let mut buffered = voice_pcm(200, 1_500);
    buffered.extend(voice_pcm(260, 0));
    at.listen(&mut al, &buffered).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while ar.events_for(74).is_empty() && Instant::now() < deadline {
        at.listen(&mut al, &[]).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(ar.events_for(74), stopped_by_voice);
    send_frame(
        &mut at,
        &mut al,
        &cancel,
        LiveServerFrame {
            input_transcript: Some("aside speech".into()),
            ..Default::default()
        },
    );
    assert!(at.heard.contains("aside speech"), "{:?}", at.heard);
}

#[test]
fn round7_control_c_voice_partial_reply_drains_all_three_sequences() {
    let cancel = Cancel::new();
    let cases = [
        (
            75,
            LiveServerFrame {
                tool_calls: vec![act_call("c75", "stale")],
                turn_complete: true,
                ..Default::default()
            },
            Some("c75"),
        ),
        (
            76,
            LiveServerFrame {
                output_transcript: Some("stale output".into()),
                turn_complete: true,
                ..Default::default()
            },
            None,
        ),
        (
            77,
            LiveServerFrame {
                interrupted: true,
                turn_complete: true,
                ..Default::default()
            },
            None,
        ),
    ];
    for (goal_id, stale_frame, call_id) in cases {
        let (mut talk, runtime) = make_simple_talk();
        let mut live = RecordingLiveSocket::default();
        voice_partial(&mut talk, &mut live, &cancel, "v", "partial");
        submit_ui(&mut talk, &mut live, goal_id, "ui");
        send_frame(&mut talk, &mut live, &cancel, stale_frame);
        if let Some(id) = call_id {
            assert!(!talk.project.is_busy());
            assert_eq!(
                tool_response_status(&live.sent, id).as_deref(),
                Some("stopped")
            );
        }
        assert!(runtime.events_for(goal_id).is_empty());
        assert_ui_settles_once(&mut talk, &mut live, &runtime, &cancel, goal_id, "ok");
    }
}

#[test]
fn round7_control_d_ui_to_ui_before_first_reply_and_fresh_ui_turn_settle_cleanly() {
    let cancel = Cancel::new();

    // 1. Real owes_reply = Some, replying = false (tool report awaiting Live reply).
    let (mut dt, dr) = make_simple_talk();
    let mut dl = RecordingLiveSocket::default();
    send_frame(
        &mut dt,
        &mut dl,
        &cancel,
        LiveServerFrame {
            input_transcript: Some("start job".into()),
            tool_calls: vec![act_call("v-job", "run job")],
            turn_complete: true,
            ..Default::default()
        },
    );
    dt.project.forget();
    dt.tell_of_project(
        &mut dl,
        Told {
            call: "v-job".into(),
            answer: json!({ "status": "done", "result": "job finished" }),
            view: None,
        },
    )
    .unwrap();
    assert!(dt.owes_reply.is_some());
    assert!(!dt.replying);
    submit_ui(&mut dt, &mut dl, 81, "next ui goal");
    assert_eq!(dt.stale_replies_awaiting_complete, 1);
    send_frame(
        &mut dt,
        &mut dl,
        &cancel,
        LiveServerFrame {
            output_transcript: Some("stale job summary".into()),
            turn_complete: true,
            ..Default::default()
        },
    );
    assert!(dr.events_for(81).is_empty());
    assert_ui_settles_once(&mut dt, &mut dl, &dr, &cancel, 81, "ui answer");

    // 2. UI-to-UI handoff before first reply arrives.
    let (mut ut, ur) = make_simple_talk();
    let mut ul = RecordingLiveSocket::default();
    submit_ui(&mut ut, &mut ul, 82, "first ui");
    submit_ui(&mut ut, &mut ul, 83, "second ui");
    assert_eq!(
        ur.events_for(82),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(ut.stale_replies_awaiting_complete, 1);
    send_frame(
        &mut ut,
        &mut ul,
        &cancel,
        LiveServerFrame {
            tool_calls: vec![act_call("stale-ui", "stale ui act")],
            turn_complete: true,
            ..Default::default()
        },
    );
    assert!(!ut.project.is_busy());
    assert_eq!(
        tool_response_status(&ul.sent, "stale-ui").as_deref(),
        Some("stopped")
    );
    assert_ui_settles_once(&mut ut, &mut ul, &ur, &cancel, 83, "second answer");

    // 3. Fresh UI turn with no prior turn outstanding settles normally.
    let (mut ft, fr) = make_simple_talk();
    let mut fl = RecordingLiveSocket::default();
    assert!(ft.owes_reply.is_none() && !ft.replying && ft.said.is_empty());
    submit_ui(&mut ft, &mut fl, 84, "fresh ui");
    assert_eq!(ft.stale_replies_awaiting_complete, 0);
    assert_ui_settles_once(&mut ft, &mut fl, &fr, &cancel, 84, "fresh answer");
}
