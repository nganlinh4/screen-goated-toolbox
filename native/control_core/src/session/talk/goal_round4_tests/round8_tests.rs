use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::round8_harness::{
    Rig, frame_act, frame_out, frame_voice_act, make_rig, stopped_by_user, tool_response_status,
    voice_pcm, wait_until,
};
use crate::host::{Cancel, LiveServerFrame};
use crate::session::Note;
use crate::types::Stopped;

#[test]
fn round8_go_on_queued_ui_act_cancelled_after_mic_takeover() {
    let Rig {
        mut talk,
        runtime,
        hands,
        stage,
        transport,
        state,
        mut live,
    } = make_rig(false);
    let (note_tx, note_rx) = mpsc::channel();
    let cancel = Cancel::new();
    let tc = cancel.clone();
    let handle = thread::spawn(move || talk.go_on(&mut live, &note_rx, &tc));

    note_tx
        .send(Note::Typed {
            goal_id: Some(801),
            text: "ui goal".into(),
        })
        .unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        state.sent().iter().any(|m| m.contains("ui goal"))
    }));
    state.push_frame(frame_out("working on it", false));
    assert!(wait_until(Duration::from_secs(3), || stage.say_count() >= 1));

    state.stage_after_stop(801, frame_act("r8-loop", "old ui action", true));
    note_tx.send(Note::MicPcm(voice_pcm(420, 1_500))).unwrap();

    let got_stopped = wait_until(Duration::from_secs(2), || {
        tool_response_status(&state.sent(), "r8-loop").as_deref() == Some("stopped")
    });
    if !got_stopped {
        thread::sleep(Duration::from_millis(80));
    }
    cancel.set();
    let _ = handle.join().unwrap();

    assert_eq!(runtime.events_for(801), stopped_by_user());
    assert!(
        got_stopped,
        "queued UI act received no stopped response: {:?}",
        state.sent()
    );
    assert_eq!(hands.job_count(), 0, "stopped UI act submitted a hands job");
    assert_eq!(
        transport.stream_calls(),
        0,
        "stopped UI act started a project"
    );
    assert!(
        runtime.events().iter().all(|(id, _, _)| id.is_some()),
        "untagged event: {:?}",
        runtime.events()
    );
}

#[test]
fn round8_direct_mic_takeover_cancels_queued_ui_act_with_and_without_partial_output() {
    let cancel = Cancel::new();

    // (a) After partial assistant output (`replying = true`).
    let mut rig = make_rig(false);
    rig.submit_ui(802, "ui goal");
    rig.frame(&cancel, frame_out("partial", false));
    rig.mic(420, 1_500);
    assert_eq!(rig.runtime.events_for(802), stopped_by_user());
    rig.frame(&cancel, frame_act("r8-d1", "old ui", true));
    rig.assert_act_cancelled("r8-d1", 802);
    assert_eq!(rig.talk.stale_replies_awaiting_complete, 0);
    assert!(!rig.talk.has_stale_turn_to_drain());

    // (b) Right after submit_ui before any output (`replying = false`).
    let mut rig = make_rig(false);
    rig.submit_ui(803, "ui goal");
    rig.mic(420, 1_500);
    assert_eq!(rig.runtime.events_for(803), stopped_by_user());
    rig.frame(&cancel, frame_act("r8-d2", "old ui", true));
    rig.assert_act_cancelled("r8-d2", 803);
    assert!(!rig.talk.has_stale_turn_to_drain());

    // (c) Multi-frame tool call then turn_complete drains and frees fresh voice.
    let mut rig = make_rig(false);
    rig.submit_ui(804, "ui goal");
    rig.frame(&cancel, frame_out("partial", false));
    let say_before = rig.stage.say_count();
    rig.mic(420, 1_500);
    rig.frame(&cancel, frame_act("r8-d3", "old ui", false));
    rig.assert_act_cancelled("r8-d3", 804);
    assert!(rig.talk.has_stale_turn_to_drain());
    rig.frame(&cancel, frame_out("old tail", true));
    assert!(!rig.talk.has_stale_turn_to_drain());
    assert_eq!(rig.stage.say_count(), say_before, "old tail leaked");
    rig.frame(&cancel, frame_voice_act("fresh", "r8-d3-new", "fresh"));
    assert!(rig.talk.project.is_busy(), "fresh voice after drain failed");
    assert_eq!(rig.talk.running_goal_id, None);
    rig.finish_done("r8-d3-new");
    let expected = vec![
        (
            Some(804),
            "stopped".into(),
            Stopped::UserSpoke.reason().into(),
        ),
        (None, "done".into(), "done".into()),
    ];
    assert_eq!(rig.runtime.events(), expected);

    // (d) Queued old output_transcript + turn_complete is drained silently.
    let mut rig = make_rig(false);
    rig.submit_ui(805, "ui goal");
    rig.mic(420, 1_500);
    rig.frame(&cancel, frame_out("stale reply", true));
    assert!(
        rig.stage.said().is_empty(),
        "leaked: {:?}",
        rig.stage.said()
    );
    assert!(rig.talk.said.is_empty());
    assert_eq!(rig.runtime.events_for(805), stopped_by_user());
    rig.frame(&cancel, frame_voice_act("fresh", "r8-d4-new", "fresh"));
    assert!(rig.talk.project.is_busy());
    assert_eq!(rig.talk.running_goal_id, None);
}

#[test]
fn round8_deferred_aside_mic_takeover_cancels_queued_ui_act() {
    let cancel = Cancel::new();
    let mut rig = make_rig(true);
    rig.submit_ui(806, "ui goal");
    rig.frame(&cancel, frame_out("partial", false));
    rig.talk.others_talked = Some(Instant::now());
    let mut buffered = voice_pcm(200, 1_500);
    buffered.extend(voice_pcm(260, 0));
    rig.talk.listen(&mut rig.live, &buffered).unwrap();
    assert!(
        wait_until(Duration::from_secs(2), || {
            if !rig.runtime.events_for(806).is_empty() {
                return true;
            }
            rig.talk.listen(&mut rig.live, &[]).unwrap();
            false
        }),
        "aside takeover never stopped UI goal 806"
    );
    assert_eq!(rig.runtime.events_for(806), stopped_by_user());
    rig.frame(&cancel, frame_act("r8-aside", "old ui", true));
    rig.assert_act_cancelled("r8-aside", 806);
    assert!(!rig.talk.has_stale_turn_to_drain());
}

#[test]
fn round8_chained_voice_then_ui_then_mic_drains_both_turns() {
    let cancel = Cancel::new();
    let mut rig = make_rig(false);
    rig.frame(
        &cancel,
        LiveServerFrame {
            input_transcript: Some("voice input".into()),
            output_transcript: Some("voice partial".into()),
            ..Default::default()
        },
    );
    rig.submit_ui(807, "ui goal");
    assert_eq!(rig.talk.stale_replies_awaiting_complete, 1);
    rig.mic(420, 1_500);
    assert_eq!(rig.runtime.events_for(807), stopped_by_user());

    // First turn_complete finishes the old voice turn.
    rig.frame(
        &cancel,
        LiveServerFrame {
            turn_complete: true,
            ..Default::default()
        },
    );
    assert_eq!(rig.talk.stale_replies_awaiting_complete, 0);
    assert!(rig.talk.has_stale_turn_to_drain());

    // Second frame carries the queued old UI act and turn_complete.
    rig.frame(&cancel, frame_act("r8-chain", "old ui", true));
    rig.assert_act_cancelled("r8-chain", 807);
    assert!(!rig.talk.has_stale_turn_to_drain());

    // After both turns drain, fresh voice action starts cleanly.
    rig.frame(&cancel, frame_voice_act("fresh", "r8-chain-new", "fresh"));
    assert!(rig.talk.project.is_busy());
    assert_eq!(rig.talk.running_goal_id, None);
}

#[test]
fn round8_control_ui_without_mic_takeover_starts_with_original_goal_id() {
    let cancel = Cancel::new();
    let mut rig = make_rig(false);
    rig.submit_ui(808, "ui goal");
    rig.frame(&cancel, frame_out("starting", false));
    rig.frame(&cancel, frame_act("r8-ui", "ui action", true));
    assert!(rig.talk.project.is_busy());
    assert_eq!(rig.talk.running_goal_id, Some(808));
    rig.finish_done("r8-ui");
    assert_eq!(
        rig.runtime.events_for(808),
        vec![("done".into(), "done".into())]
    );
}

#[test]
fn round8_control_interrupted_ui_then_fresh_voice_starts_untagged_work() {
    let cancel = Cancel::new();

    // Direct path.
    let mut rig = make_rig(false);
    rig.submit_ui(809, "ui goal");
    rig.frame(&cancel, frame_out("partial", false));
    rig.mic(420, 1_500);
    assert_eq!(rig.runtime.events_for(809), stopped_by_user());
    rig.frame(
        &cancel,
        LiveServerFrame {
            interrupted: true,
            turn_complete: true,
            ..Default::default()
        },
    );
    rig.frame(&cancel, frame_voice_act("new voice", "r8-vd", "voice"));
    assert!(rig.talk.project.is_busy());
    assert_eq!(rig.talk.running_goal_id, None);
    rig.finish_done("r8-vd");
    assert_eq!(
        rig.runtime.events(),
        vec![
            (
                Some(809),
                "stopped".into(),
                Stopped::UserSpoke.reason().into(),
            ),
            (None, "done".into(), "done".into()),
        ]
    );

    // Real Talk::go_on loop path.
    let Rig {
        mut talk,
        runtime,
        stage,
        state,
        mut live,
        ..
    } = make_rig(false);
    let (note_tx, note_rx) = mpsc::channel();
    let loop_cancel = Cancel::new();
    let tc = loop_cancel.clone();
    let handle = thread::spawn(move || talk.go_on(&mut live, &note_rx, &tc));

    note_tx
        .send(Note::Typed {
            goal_id: Some(810),
            text: "ui goal".into(),
        })
        .unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        state.sent().iter().any(|m| m.contains("ui goal"))
    }));
    state.push_frame(frame_out("partial", false));
    assert!(wait_until(Duration::from_secs(3), || stage.say_count() >= 1));

    state.stage_after_stop(
        810,
        LiveServerFrame {
            interrupted: true,
            turn_complete: true,
            ..Default::default()
        },
    );
    note_tx.send(Note::MicPcm(voice_pcm(420, 1_500))).unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        !runtime.events_for(810).is_empty() && state.gated.lock().unwrap().is_none()
    }));
    note_tx.send(Note::MicPcm(voice_pcm(1_200, 0))).unwrap();
    state.push_frame(frame_voice_act("new voice", "r8-vl", "voice"));
    let completed = wait_until(Duration::from_secs(3), || {
        runtime
            .events()
            .iter()
            .any(|(id, status, _)| id.is_none() && status == "done")
    });
    loop_cancel.set();
    let _ = handle.join().unwrap();

    assert_eq!(runtime.events_for(810), stopped_by_user());
    assert!(
        completed,
        "fresh voice action did not complete in go_on: {:?}",
        runtime.events()
    );
}
