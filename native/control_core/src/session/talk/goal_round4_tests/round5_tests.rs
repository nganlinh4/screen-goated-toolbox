use super::stubs::{
    RecordingLiveSocket, act_call, make_simple_talk, wait_for_events, wait_for_typed,
};
use crate::host::{Cancel, LiveServerFrame};
use crate::session::talk::Talk;

fn start_goal_with_partial_output(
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

#[test]
fn round5_f4_superseded_in_flight_turn_complete_never_completes_replacement_goal() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_goal_with_partial_output(&mut talk, &mut live, &cancel, 1, "first goal", "partial A");

    talk.begin_typed(&mut live, Some(2), "second goal".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);
    assert_eq!(
        runtime.events_for(1),
        vec![("stopped".into(), "superseded".into())]
    );
    assert!(runtime.events_for(2).is_empty());

    // Terminal frame belonging to A arrives after B has become active.
    talk.take_frame(
        &mut live,
        LiveServerFrame {
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    let drain_deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    while runtime.events_for(2).is_empty() && std::time::Instant::now() < drain_deadline {
        talk.check_stalled(&mut live).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        runtime.events_for(2).is_empty(),
        "stale turn_complete from A completed replacement B: {:?}",
        runtime.events_for(2)
    );
    assert!(
        matches!(
            talk.pending_goal,
            Some(crate::session::talk::continuity::PendingGoal::Active(2))
        ),
        "stale turn_complete from A shifted B out of Active: {:?}",
        talk.pending_goal
    );

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("B answer".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    wait_for_events(&mut talk, &mut live, &runtime, 2);

    assert_eq!(
        runtime.events_for(1),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(
        runtime.events_for(2),
        vec![("done".into(), "B answer".into())]
    );
}

#[test]
fn round5_f4_superseded_in_flight_interrupted_and_turn_complete_never_interrupts_replacement() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_goal_with_partial_output(&mut talk, &mut live, &cancel, 11, "first goal", "partial A");

    talk.begin_typed(&mut live, Some(12), "second goal".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);
    assert_eq!(
        runtime.events_for(11),
        vec![("stopped".into(), "superseded".into())]
    );
    assert!(runtime.events_for(12).is_empty());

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
        runtime.events_for(12).is_empty(),
        "stale interrupted+turn_complete from A interrupted replacement B: {:?}",
        runtime.events_for(12)
    );

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("B answer".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    wait_for_events(&mut talk, &mut live, &runtime, 12);

    assert_eq!(
        runtime.events_for(11),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(
        runtime.events_for(12),
        vec![("done".into(), "B answer".into())]
    );
}

#[test]
fn round5_f4_superseded_in_flight_interrupted_then_turn_complete_never_interrupts_replacement() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_goal_with_partial_output(&mut talk, &mut live, &cancel, 21, "first goal", "partial A");

    talk.begin_typed(&mut live, Some(22), "second goal".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);
    assert_eq!(
        runtime.events_for(21),
        vec![("stopped".into(), "superseded".into())]
    );
    assert!(runtime.events_for(22).is_empty());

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
    assert!(
        runtime.events_for(22).is_empty(),
        "stale interrupted frame from A interrupted replacement B: {:?}",
        runtime.events_for(22)
    );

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
        runtime.events_for(22).is_empty(),
        "stale trailing turn_complete from A completed replacement B: {:?}",
        runtime.events_for(22)
    );

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("B answer".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    wait_for_events(&mut talk, &mut live, &runtime, 22);

    assert_eq!(
        runtime.events_for(21),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(
        runtime.events_for(22),
        vec![("done".into(), "B answer".into())]
    );
}

#[test]
fn round5_f4_superseded_in_flight_trailing_output_and_tool_call_never_leak_to_replacement() {
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_goal_with_partial_output(&mut talk, &mut live, &cancel, 31, "first goal", "partial A");

    talk.begin_typed(&mut live, Some(32), "second goal".into())
        .unwrap();
    wait_for_typed(&mut talk, &mut live);

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("trailing A".into()),
            tool_calls: vec![act_call("stale-c1", "stale action")],
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    assert!(runtime.events_for(32).is_empty());
    assert_eq!(talk.running_goal_id, None);
    assert!(
        live.sent.iter().any(|m| m.contains("stale-c1")),
        "stale tool call must be answered as cancelled: {:?}",
        live.sent
    );

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("B answer".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    wait_for_events(&mut talk, &mut live, &runtime, 32);

    assert_eq!(
        runtime.events_for(31),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(
        runtime.events_for(32),
        vec![("done".into(), "B answer".into())]
    );
}

#[test]
fn round5_f4_superseded_in_flight_drains_cleanly_while_replacement_is_routing_and_after_interrupt()
{
    // Order 2 with A's terminal frame arriving before B leaves Routing.
    let (mut talk, runtime) = make_simple_talk();
    let mut live = RecordingLiveSocket::default();
    let cancel = Cancel::new();

    start_goal_with_partial_output(&mut talk, &mut live, &cancel, 41, "first goal", "partial A");
    talk.begin_typed(&mut live, Some(42), "second goal".into())
        .unwrap();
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
    wait_for_typed(&mut talk, &mut live);

    talk.take_frame(
        &mut live,
        LiveServerFrame {
            output_transcript: Some("B answer".into()),
            turn_complete: true,
            ..LiveServerFrame::default()
        },
        &cancel,
    )
    .unwrap();
    wait_for_events(&mut talk, &mut live, &runtime, 42);

    assert_eq!(
        runtime.events_for(41),
        vec![("stopped".into(), "superseded".into())]
    );
    assert_eq!(
        runtime.events_for(42),
        vec![("done".into(), "B answer".into())]
    );

    // Order 1: A interrupted before B arrives, then A's trailing turn_complete arrives after B is active.
    let (mut order1_talk, order1_runtime) = make_simple_talk();
    let mut order1_live = RecordingLiveSocket::default();
    start_goal_with_partial_output(
        &mut order1_talk,
        &mut order1_live,
        &cancel,
        51,
        "first goal",
        "partial A",
    );
    order1_talk
        .take_frame(
            &mut order1_live,
            LiveServerFrame {
                interrupted: true,
                turn_complete: false,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    assert_eq!(
        order1_runtime.events_for(51),
        vec![("stopped".into(), "interrupted".into())]
    );

    order1_talk
        .begin_typed(&mut order1_live, Some(52), "second goal".into())
        .unwrap();
    wait_for_typed(&mut order1_talk, &mut order1_live);
    order1_talk
        .take_frame(
            &mut order1_live,
            LiveServerFrame {
                turn_complete: true,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    assert!(order1_runtime.events_for(52).is_empty());

    order1_talk
        .take_frame(
            &mut order1_live,
            LiveServerFrame {
                output_transcript: Some("B answer".into()),
                turn_complete: true,
                ..LiveServerFrame::default()
            },
            &cancel,
        )
        .unwrap();
    wait_for_events(&mut order1_talk, &mut order1_live, &order1_runtime, 52);

    assert_eq!(
        order1_runtime.events_for(51),
        vec![("stopped".into(), "interrupted".into())]
    );
    assert_eq!(
        order1_runtime.events_for(52),
        vec![("done".into(), "B answer".into())]
    );
}
