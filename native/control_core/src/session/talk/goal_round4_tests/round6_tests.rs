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
use crate::host::{Cancel, Host, HostLiveSocket, HostTransport, HttpResponse, LiveServerFrame};
use crate::session::SessionInputs;

struct NotStopTransport;
impl HostTransport for NotStopTransport {
    fn http_post_json(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &str,
        _: Duration,
        _: &Cancel,
    ) -> Result<HttpResponse> {
        Ok(HttpResponse {
            status: 200,
            body: json!({ "answers": { "n000": { "noul": 0.05 } } }).to_string(),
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

fn make_follow_up_talk() -> (Talk, Arc<RecordingRuntime>) {
    let runtime = Arc::new(RecordingRuntime::new());
    let host = Host {
        transport: Arc::new(NotStopTransport),
        eyes: Arc::new(DummyEyes),
        hands: Arc::new(RecordingHands::new()),
        stage: Arc::new(DummyStage),
        orb_audio: Arc::new(DummyOrb),
        runtime: Arc::clone(&runtime) as _,
    };
    let talk = Talk::new(
        host,
        "test-key".to_string(),
        &SessionInputs::default(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    (talk, runtime)
}

fn start_voice_partial_reply(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    cancel: &Cancel,
    input: &str,
    partial: &str,
) {
    talk.take_frame(
        live,
        LiveServerFrame {
            input_transcript: Some(input.into()),
            ..LiveServerFrame::default()
        },
        cancel,
    )
    .unwrap();
    talk.take_frame(
        live,
        LiveServerFrame {
            output_transcript: Some(partial.into()),
            ..LiveServerFrame::default()
        },
        cancel,
    )
    .unwrap();
}

fn start_ui_partial_reply(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    cancel: &Cancel,
    id: u64,
    text: &str,
    partial: &str,
) {
    talk.begin_typed(live, Some(id), text.into()).unwrap();
    wait_for_typed(talk, live);
    talk.take_frame(
        live,
        LiveServerFrame {
            output_transcript: Some(partial.into()),
            ..LiveServerFrame::default()
        },
        cancel,
    )
    .unwrap();
}

fn tool_response_status(sent: &[String], call_id: &str) -> Option<String> {
    for raw in sent {
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let Some(responses) = value["toolResponse"]["functionResponses"].as_array() else {
            continue;
        };
        for response in responses {
            if response["id"].as_str() == Some(call_id) {
                return response["response"]["status"].as_str().map(str::to_string);
            }
        }
    }
    None
}

fn poll_stall_briefly(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    runtime: &RecordingRuntime,
    goal_id: u64,
) {
    let deadline = Instant::now() + Duration::from_millis(250);
    while runtime.events_for(goal_id).is_empty() && Instant::now() < deadline {
        talk.check_stalled(live).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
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

fn assert_ui_answer_settles_once(
    talk: &mut Talk,
    live: &mut RecordingLiveSocket,
    runtime: &RecordingRuntime,
    cancel: &Cancel,
    goal_id: u64,
    answer: &str,
) {
    talk.take_frame(
        live,
        LiveServerFrame {
            output_transcript: Some(answer.into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        cancel,
    )
    .unwrap();
    wait_for_events(talk, live, runtime, goal_id);
    assert_eq!(
        runtime.events_for(goal_id),
        vec![("done".into(), answer.into())]
    );
}

#[test]
fn round6_voice_to_ui_trailing_output_and_act_cancels_call_and_preserves_ui_goal() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_voice_partial_reply(&mut talk, &mut live, &cancel, "voice input", "partial");
    talk.begin_typed(&mut live, Some(101), "ui goal".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("trailing voice".into()),
            tool_calls: vec![act_call("voice-c1", "stale voice action")],
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();

    assert!(
        !talk.project.is_busy(),
        "stale voice act call started project under UI goal"
    );
    assert_eq!(talk.running_goal_id, None);
    assert_eq!(
        tool_response_status(&live.sent, "voice-c1").as_deref(),
        Some("stopped"),
        "stale voice act call must be answered with stopped_calls: {:?}",
        live.sent
    );
    assert!(runtime.events_for(101).is_empty());
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(101)));

    assert_ui_answer_settles_once(&mut talk, &mut live, &runtime, &cancel, 101, "ui answer");
}

#[test]
fn round6_voice_to_ui_turn_complete_alone_never_completes_ui_goal() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_voice_partial_reply(&mut talk, &mut live, &cancel, "voice input", "partial");
    talk.begin_typed(&mut live, Some(102), "ui goal".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    poll_stall_briefly(&mut talk, &mut live, &runtime, 102);

    assert!(
        runtime.events_for(102).is_empty(),
        "stale voice turn_complete settled UI goal: {:?}",
        runtime.events_for(102)
    );
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(102)));

    assert_ui_answer_settles_once(&mut talk, &mut live, &runtime, &cancel, 102, "ui answer");
}

#[test]
fn round6_voice_to_ui_interrupted_and_turn_complete_never_interrupts_ui_goal() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_voice_partial_reply(&mut talk, &mut live, &cancel, "voice input", "partial");
    talk.begin_typed(&mut live, Some(103), "ui goal".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            interrupted: true,
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();

    assert!(
        runtime.events_for(103).is_empty(),
        "stale voice interrupted+turn_complete settled UI goal: {:?}",
        runtime.events_for(103)
    );
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(103)));

    assert_ui_answer_settles_once(&mut talk, &mut live, &runtime, &cancel, 103, "ui answer");
}

#[test]
fn round6_voice_to_ui_audio_only_reply_and_routing_phase_drain_cleanly() {
    let cancel = Cancel::new();

    // Audio-only voice response (no transcript text yet).
    let (mut audio_talk, audio_runtime) = make_simple_talk();
    let mut audio_live = RecordingLiveSocket::default();
    audio_talk
        .take_frame(
            &mut audio_live,
            LiveServerFrame {
                input_transcript: Some("voice input".into()),
                audio_chunks: vec![vec![0x01, 0x00, 0x02, 0x00]],
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    audio_talk
        .begin_typed(&mut audio_live, Some(104), "ui goal".into())
        .unwrap();
    wait_for_typed(&mut audio_talk, &mut audio_live);
    audio_talk
        .take_frame(
            &mut audio_live,
            LiveServerFrame {
                tool_calls: vec![act_call("voice-c4", "stale audio action")],
                turn_complete: true,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    assert!(!audio_talk.project.is_busy());
    assert_eq!(
        tool_response_status(&audio_live.sent, "voice-c4").as_deref(),
        Some("stopped")
    );
    assert_eq!(audio_talk.pending_goal, Some(PendingGoal::Active(104)));
    assert_ui_answer_settles_once(
        &mut audio_talk,
        &mut audio_live,
        &audio_runtime,
        &cancel,
        104,
        "ui answer",
    );

    // Voice turn finishes while the new UI goal is still in Routing.
    let (mut route_talk, route_runtime) = make_simple_talk();
    let mut route_live = RecordingLiveSocket::default();
    start_voice_partial_reply(
        &mut route_talk,
        &mut route_live,
        &cancel,
        "voice input",
        "partial",
    );
    route_talk
        .begin_typed(&mut route_live, Some(105), "ui goal".into())
        .unwrap();
    route_talk
        .take_frame(
            &mut route_live,
            LiveServerFrame {
                output_transcript: Some("trailing voice".into()),
                tool_calls: vec![act_call("voice-c5", "stale routing action")],
                turn_complete: true,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    assert!(!route_talk.project.is_busy());
    assert_eq!(
        tool_response_status(&route_live.sent, "voice-c5").as_deref(),
        Some("stopped")
    );
    assert_eq!(route_talk.pending_goal, Some(PendingGoal::Routing(105)));
    wait_for_typed(&mut route_talk, &mut route_live);
    assert_eq!(route_talk.pending_goal, Some(PendingGoal::Active(105)));
    assert_ui_answer_settles_once(
        &mut route_talk,
        &mut route_live,
        &route_runtime,
        &cancel,
        105,
        "ui answer",
    );
}

fn assert_ui_handoff_drains(
    old_id: u64,
    new_id: u64,
    stale_frame: LiveServerFrame,
    stale_call_id: Option<&str>,
    poll_stall: bool,
) {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_ui_partial_reply(&mut talk, &mut live, &cancel, old_id, "first", "partial");
    talk.begin_typed(&mut live, Some(new_id), "second".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);
    talk.take_frame(&mut live, stale_frame, &cancel).unwrap();
    if poll_stall {
        poll_stall_briefly(&mut talk, &mut live, &runtime, new_id);
    }
    if let Some(call_id) = stale_call_id {
        assert!(!talk.project.is_busy());
        assert_eq!(talk.running_goal_id, None);
        assert_eq!(
            tool_response_status(&live.sent, call_id).as_deref(),
            Some("stopped")
        );
    }
    assert_eq!(
        runtime.events_for(old_id),
        vec![("stopped".into(), "superseded".into())]
    );
    assert!(runtime.events_for(new_id).is_empty());
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(new_id)));
    assert_ui_answer_settles_once(&mut talk, &mut live, &runtime, &cancel, new_id, "ui answer");
}

#[test]
fn round6_ui_to_ui_matching_frame_sequences_cancel_stale_calls_and_settle_once() {
    // 1. Trailing output + act + turn_complete.
    assert_ui_handoff_drains(
        201,
        202,
        LiveServerFrame {
            output_transcript: Some("trailing first".into()),
            tool_calls: vec![act_call("ui-c1", "stale ui action")],
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        Some("ui-c1"),
        false,
    );
    // 2. turn_complete alone.
    assert_ui_handoff_drains(
        211,
        212,
        LiveServerFrame {
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        None,
        true,
    );
    // 3. interrupted + turn_complete.
    assert_ui_handoff_drains(
        221,
        222,
        LiveServerFrame {
            interrupted: true,
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        None,
        false,
    );
}

#[test]
fn round6_legitimate_ongoing_work_and_voice_follow_up_remain_preserved() {
    let cancel = Cancel::new();

    // Voice-started project continues and accepts a voice follow-up call cleanly.
    let (mut voice_talk, _voice_runtime) = make_simple_talk();
    let mut voice_live = RecordingLiveSocket::default();
    voice_talk
        .take_frame(
            &mut voice_live,
            LiveServerFrame {
                input_transcript: Some("start work".into()),
                tool_calls: vec![act_call("v1", "initial action")],
                turn_complete: true,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    assert!(voice_talk.project.is_busy());
    assert_eq!(voice_talk.running_goal_id, None);
    assert_eq!(voice_talk.stale_replies_awaiting_complete, 0);

    voice_talk
        .take_frame(
            &mut voice_live,
            LiveServerFrame {
                input_transcript: Some("adjust work".into()),
                tool_calls: vec![act_call("v2", "follow-up action")],
                turn_complete: true,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    assert!(voice_talk.project.is_busy());
    assert_eq!(voice_talk.running_goal_id, None);
    assert_eq!(
        tool_response_status(&voice_live.sent, "v1").as_deref(),
        Some("running")
    );
    assert_eq!(tool_response_status(&voice_live.sent, "v2"), None);
    finish_project_done(&mut voice_talk, &mut voice_live, "v2");
    assert!(!voice_talk.project.is_busy());

    // After a voice turn already finished, a non-stopping UI follow-up leaves the running voice project alone.
    let (mut mixed_talk, mixed_runtime) = make_follow_up_talk();
    let mut mixed_live = RecordingLiveSocket::default();
    mixed_talk
        .take_frame(
            &mut mixed_live,
            LiveServerFrame {
                input_transcript: Some("start work".into()),
                tool_calls: vec![act_call("v3", "ongoing action")],
                turn_complete: true,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    mixed_talk
        .begin_typed(&mut mixed_live, Some(301), "typed follow-up".into())
        .unwrap();
    wait_for_typed(&mut mixed_talk, &mut mixed_live);
    assert_eq!(mixed_talk.stale_replies_awaiting_complete, 0);
    assert!(mixed_talk.project.is_busy());
    assert_eq!(mixed_talk.running_goal_id, None);

    finish_project_done(&mut mixed_talk, &mut mixed_live, "v3");
    assert!(mixed_runtime.events_for(301).is_empty());
    assert_ui_answer_settles_once(
        &mut mixed_talk,
        &mut mixed_live,
        &mixed_runtime,
        &cancel,
        301,
        "ui answer",
    );
}

#[test]
fn round6_chained_voice_then_ui_then_ui_drains_both_stale_turns_in_order() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_voice_partial_reply(&mut talk, &mut live, &cancel, "voice input", "partial");
    talk.begin_typed(&mut live, Some(401), "first ui".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);
    talk.begin_typed(&mut live, Some(402), "second ui".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);

    assert_eq!(
        runtime.events_for(401),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(talk.stale_replies_awaiting_complete, 2);

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            tool_calls: vec![act_call("stale-v", "stale voice action")],
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert!(!talk.project.is_busy());
    assert_eq!(
        tool_response_status(&live.sent, "stale-v").as_deref(),
        Some("stopped")
    );
    assert_eq!(talk.stale_replies_awaiting_complete, 1);
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(402)));

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            interrupted: true,
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(talk.stale_replies_awaiting_complete, 0);
    assert!(runtime.events_for(402).is_empty());
    assert_eq!(talk.pending_goal, Some(PendingGoal::Active(402)));

    assert_ui_answer_settles_once(&mut talk, &mut live, &runtime, &cancel, 402, "final answer");
}
