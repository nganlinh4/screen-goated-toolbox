use super::*;
use crate::session::Note;

struct SilentOrb;
impl crate::host::HostOrbAudio for SilentOrb {
    fn set_orb_state(&self, _: &str, _: Option<&str>) {}
    fn play_pcm(&self, _: &[i16], _: u32) {
        panic!("unexpected playback");
    }
    fn stop_playback(&self) {}
    fn playback_loudness(&self) -> Option<f64> {
        None
    }
    fn take_mic_pcm(&self) -> Vec<i16> {
        panic!("unexpected microphone read");
    }
    fn set_mic_enabled(&self, enabled: bool) {
        assert!(!enabled);
    }
}

#[test]
fn explicit_text_mode_bypasses_live_and_audio_even_if_switches_default_to_on() {
    let runtime = Arc::new(RecordingRuntime {
        key: Some("offline".into()),
        ..RecordingRuntime::new()
    });
    assert!(runtime.catalog().live_api_model.is_empty());
    let host = Host {
        transport: Arc::new(StallTransport(None)),
        eyes: Arc::new(DummyEyes),
        hands: Arc::new(RecordingHands::new()),
        stage: Arc::new(DummyStage),
        orb_audio: Arc::new(SilentOrb),
        runtime: Arc::clone(&runtime) as _,
    };
    let (sender, notes) = std::sync::mpsc::channel();
    sender
        .send(Note::SetSwitches {
            voice_on: true,
            ear_on: true,
        })
        .unwrap();
    sender.send(command(4)).unwrap();
    sender.send(Note::StopActing).unwrap();
    drop(sender);
    crate::session::converse(
        host,
        SessionInputs {
            text_only: true,
            ..SessionInputs::default()
        },
        notes,
        Cancel::new(),
        Arc::new(Mutex::new(None)),
    )
    .unwrap();
    assert_eq!(runtime.events_for(4).len(), 1);
    assert_eq!(runtime.events_for(4)[0].0, "stopped");
}

fn command(id: u64) -> Note {
    Note::Typed {
        goal_id: Some(id),
        text: "  goal  ".into(),
    }
}

#[test]
fn typed_commands_use_one_project_and_stop_keeps_terminal_ids_distinct() {
    let (mut talk, runtime, _) = make_talk(None);
    talk.text_note(command(1));
    assert!(talk.project.is_busy());
    assert_eq!(talk.requests.latest(), Some("goal"));
    assert!(!talk.meanings.pending_text());
    talk.text_note(command(2));
    assert_eq!(runtime.events_for(1).len(), 1);
    assert_eq!(runtime.events_for(1)[0].0, "stopped");
    assert_eq!(talk.running_goal_id, Some(2));
    talk.text_note(Note::StopActing);
    talk.text_note(Note::StopActing);
    assert!(!talk.project.is_busy());
    assert_eq!(runtime.events_for(2).len(), 1);
    assert_eq!(runtime.events_for(2)[0].0, "stopped");
    talk.text_note(command(3));
    talk.project.forget();
    talk.record_result(
        &Told {
            call: String::new(),
            answer: json!({"status":"done","result":"verified"}),
            view: None,
        },
        true,
    );
    assert_eq!(runtime.events_for(3).len(), 1);
    assert_eq!(runtime.events_for(3)[0].0, "done");
    assert!(runtime.events_for(3)[0].1.contains("verified"));
}

#[test]
fn silent_loop_ignores_audio_switches_and_rejects_invalid_commands_without_live() {
    let (mut talk, runtime, _) = make_talk(None);
    talk.ear_on = false;
    talk.voice_on = false;
    talk.max_command_chars = 2;
    let (sender, notes) = std::sync::mpsc::channel();
    for note in [
        Note::SwitchVoice,
        Note::SwitchEar,
        Note::MicPcm(vec![12]),
        command(1),
    ] {
        sender.send(note).unwrap();
    }
    drop(sender);
    talk.run_text(&notes, &Cancel::new());
    assert!(!talk.ear_on && !talk.voice_on && talk.mic_queue.is_empty());
    assert!(!talk.project.is_busy());
    assert_eq!(runtime.events_for(1)[0].0, "problem");
}
