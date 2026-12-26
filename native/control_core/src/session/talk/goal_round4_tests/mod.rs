mod round5_tests;
mod round6_tests;
mod round7_tests;
mod round8_harness;
mod round8_tests;
mod stubs;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::super::reflex::DirectAction;
use super::ReflexInput;
use crate::host::{Cancel, LiveServerFrame};
use crate::types::PlaybackAction;
use stubs::{
    CapturingTransport, MinimalEyes, RecordingLiveSocket, accept_goal, act_call, done_report,
    make_simple_talk, make_talk_with, wait_for_events, wait_for_typed,
};

#[test]
fn round4_f2_superseded_ui_goal_text_never_reaches_replacement() {
    // 1. Live socket dispatch path (with first classification held mid-flight).
    let (transport, release) = CapturingTransport::new(false, true);
    let transport = Arc::new(transport);
    let (mut talk, runtime, _) = make_talk_with(Arc::clone(&transport) as _, Arc::new(MinimalEyes));
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    talk.begin_typed(&mut live, Some(1), "first goal".into())
        .unwrap();
    talk.begin_typed(&mut live, Some(2), "second goal".into())
        .unwrap();
    release.store(true, Ordering::SeqCst);
    wait_for_typed(&mut talk, &mut live);

    assert_eq!(
        runtime.events_for(1),
        vec![("stopped".into(), "superseded".into())]
    );
    let bodies = transport.bodies();
    let second_bodies: Vec<_> = bodies
        .iter()
        .filter(|b| b.contains("second goal"))
        .collect();
    assert!(
        !second_bodies.is_empty(),
        "replacement was never classified"
    );
    assert!(
        second_bodies.iter().all(|b| !b.contains("first goal")),
        "superseded text leaked into replacement classification: {second_bodies:?}"
    );
    assert!(
        live.sent.iter().any(|m| m.contains("second goal")),
        "replacement never reached Live: {:?}",
        live.sent
    );
    assert!(
        live.sent.iter().all(|m| !m.contains("first goal")),
        "superseded text leaked into Live socket: {:?}",
        live.sent
    );

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("Handled.".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    wait_for_events(&mut talk, &mut live, &runtime, 2);
    assert_eq!(runtime.events_for(1).len(), 1);
    assert_eq!(
        runtime.events_for(2),
        vec![("done".into(), "Handled.".into())]
    );

    // 2. Direct reflex dispatch path.
    let (reflex_transport, reflex_release) = CapturingTransport::new(true, true);
    let reflex_transport = Arc::new(reflex_transport);
    let (mut reflex_talk, reflex_runtime, reflex_hands) =
        make_talk_with(Arc::clone(&reflex_transport) as _, Arc::new(MinimalEyes));
    let mut reflex_live = RecordingLiveSocket::default();

    reflex_talk
        .begin_typed(&mut reflex_live, Some(10), "stale reflex text".into())
        .unwrap();
    reflex_talk
        .begin_typed(&mut reflex_live, Some(11), "fresh reflex text".into())
        .unwrap();
    reflex_release.store(true, Ordering::SeqCst);
    wait_for_typed(&mut reflex_talk, &mut reflex_live);

    assert_eq!(
        reflex_runtime.events_for(10),
        vec![("stopped".into(), "superseded".into())]
    );
    let reflex_bodies = reflex_transport.bodies();
    let fresh_bodies: Vec<_> = reflex_bodies
        .iter()
        .filter(|b| b.contains("fresh reflex text"))
        .collect();
    assert!(
        !fresh_bodies.is_empty(),
        "replacement reflex was never classified"
    );
    assert!(
        fresh_bodies
            .iter()
            .all(|b| !b.contains("stale reflex text")),
        "superseded reflex text leaked into classification: {fresh_bodies:?}"
    );
    assert_eq!(reflex_hands.job_count(), 1);
    let reflex = reflex_talk
        .pending_reflex
        .take()
        .expect("replacement should dispatch direct reflex");
    match reflex.input {
        ReflexInput::Typed(ref text) => assert_eq!(text, "fresh reflex text"),
        ReflexInput::Voice(_) => panic!("expected typed reflex input"),
    }
    reflex_talk
        .finish_reflex(&mut reflex_live, reflex, done_report(""))
        .unwrap();
    assert_eq!(reflex_runtime.events_for(10).len(), 1);
    assert_eq!(reflex_runtime.events_for(11).len(), 1);
    assert_eq!(reflex_runtime.events_for(11)[0].0, "done");
}

#[test]
fn round4_f2_same_turn_fragments_and_voice_queue_remain_preserved() {
    // Untagged same-turn fragments still join cleanly.
    let (mut talk, _) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    talk.begin_typed(&mut live, None, "part 1".into()).unwrap();
    talk.begin_typed(&mut live, None, "part 2".into()).unwrap();
    wait_for_typed(&mut talk, &mut live);
    assert!(
        live.sent.iter().any(|m| m.contains("part 1\\npart 2")),
        "expected untagged fragments joined in Live message: {:?}",
        live.sent
    );

    // Same UI goal ID fragments still join cleanly without superseding.
    let (mut same_talk, same_runtime) = make_simple_talk();
    let mut same_live = RecordingLiveSocket::default();
    let cancel = Cancel::new();
    same_talk
        .begin_typed(&mut same_live, Some(7), "frag A".into())
        .unwrap();
    same_talk
        .begin_typed(&mut same_live, Some(7), "frag B".into())
        .unwrap();
    wait_for_typed(&mut same_talk, &mut same_live);
    assert!(same_runtime.events_for(7).is_empty());
    assert!(
        same_live.sent.iter().any(|m| m.contains("frag A\\nfrag B")),
        "expected same-id fragments joined in Live message: {:?}",
        same_live.sent
    );
    same_talk
        .take_frame(
            &mut same_live,
            LiveServerFrame {
                output_transcript: Some("Ok.".into()),
                turn_complete: true,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    wait_for_events(&mut same_talk, &mut same_live, &same_runtime, 7);
    assert_eq!(
        same_runtime.events_for(7),
        vec![("done".into(), "Ok.".into())]
    );

    // Queued untagged voice entry stays intact when a UI goal supersedes another queued UI goal.
    let (mut q_talk, q_runtime) = make_simple_talk();
    let mut q_live = RecordingLiveSocket::default();
    q_talk.run_reflex(
        &DirectAction::Playback {
            action: PlaybackAction::Pause,
        },
        ReflexInput::Voice(vec![1, 2]),
    );
    q_talk
        .take_call(&mut q_live, act_call("v1", "voice-queued"))
        .unwrap();
    accept_goal(&mut q_talk, &mut q_live, 1, "ui-old");
    q_talk
        .take_call(&mut q_live, act_call("u1", "ui-old"))
        .unwrap();
    q_talk
        .begin_typed(&mut q_live, Some(2), "ui-new".into())
        .unwrap();
    wait_for_typed(&mut q_talk, &mut q_live);
    assert_eq!(
        q_runtime.events_for(1),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(
        q_talk.waiting.iter().cloned().collect::<Vec<_>>(),
        vec![(None, "voice-queued".into())]
    );
}

#[test]
fn round4_f6_interrupted_then_turn_complete_never_reports_done() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    accept_goal(&mut talk, &mut live, 60, "speak-then-cut");
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            interrupted: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();

    assert_eq!(
        runtime.events_for(60),
        vec![("stopped".into(), "interrupted".into())]
    );
}

#[test]
fn round4_f6_interrupted_and_turn_complete_in_same_frame_never_reports_done() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    accept_goal(&mut talk, &mut live, 61, "cut-in-one-frame");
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

    assert_eq!(
        runtime.events_for(61),
        vec![("stopped".into(), "interrupted".into())]
    );
}

#[test]
fn round4_f6_cut_off_turn_complete_never_settles_replacement_goal() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    accept_goal(&mut talk, &mut live, 62, "first-reply");
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            interrupted: true,
            turn_complete: false,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(
        runtime.events_for(62),
        vec![("stopped".into(), "interrupted".into())]
    );

    accept_goal(&mut talk, &mut live, 63, "replacement-reply");
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert!(
        runtime.events_for(63).is_empty(),
        "stale cut-off turn_complete settled replacement goal: {:?}",
        runtime.events_for(63)
    );

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("Replacement answer.".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    wait_for_events(&mut talk, &mut live, &runtime, 63);
    assert_eq!(
        runtime.events_for(63),
        vec![("done".into(), "Replacement answer.".into())]
    );
    assert_eq!(runtime.events_for(62).len(), 1);
}

#[test]
fn round4_f6_normal_tool_free_reply_still_completes_once() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    accept_goal(&mut talk, &mut live, 64, "normal-question");
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("Normal reply.".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    wait_for_events(&mut talk, &mut live, &runtime, 64);

    assert_eq!(
        runtime.events_for(64),
        vec![("done".into(), "Normal reply.".into())]
    );
}
