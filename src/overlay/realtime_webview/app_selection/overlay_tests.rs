use super::{
    AppSelectionCancel, Owner, PendingCancel, PreviousCaptureState, cancel_policy_for_transition,
    default_cancel_policy, owner_matches, should_keep_existing_owner,
};

fn state(source: &str, model: &str, tts_enabled: bool, app_pid: u32) -> PreviousCaptureState {
    PreviousCaptureState {
        audio_source: source.to_string(),
        transcription_model: model.to_string(),
        tts_enabled,
        app_pid,
        app_name: if app_pid > 0 {
            "App".to_string()
        } else {
            String::new()
        },
        app_candidate: None,
    }
}

#[test]
fn selector_rejects_retired_session_engine_renderer_and_operation() {
    let owner = Owner {
        id: 1,
        session: 2,
        engine: 3,
        renderer: 4,
    };
    assert!(owner_matches(Some(owner), owner, 2, 3, false, true));
    assert!(!owner_matches(Some(owner), owner, 5, 3, false, true));
    assert!(!owner_matches(Some(owner), owner, 2, 6, false, true));
    assert!(!owner_matches(Some(owner), owner, 2, 3, true, true));
    assert!(!owner_matches(Some(owner), owner, 2, 3, false, false));
    assert!(!owner_matches(
        Some(Owner { id: 7, ..owner }),
        owner,
        2,
        3,
        false,
        true
    ));
}

#[test]
fn forced_launch_cancel_pauses_for_manual_pick_while_optional_mode_uses_loopback() {
    assert!(matches!(
        default_cancel_policy(true),
        AppSelectionCancel::AwaitManualSelection
    ));
    assert!(matches!(
        default_cancel_policy(false),
        AppSelectionCancel::DeviceLoopbackWithoutTts
    ));
    assert!(matches!(
        cancel_policy_for_transition(state("device", "direct", true, 0), true, true),
        AppSelectionCancel::AwaitManualSelection
    ));
    assert!(matches!(
        cancel_policy_for_transition(state("device", "direct", true, 0), true, false),
        AppSelectionCancel::DeviceLoopbackWithoutTts
    ));
}

#[test]
fn mid_session_cancel_restores_runnable_state_without_reopening_picker() {
    let mic = cancel_policy_for_transition(state("mic", "direct", true, 0), true, true);
    assert!(matches!(mic, AppSelectionCancel::Restore(prev) if prev.audio_source == "mic"));

    let active_app = cancel_policy_for_transition(state("device", "direct", true, 42), true, true);
    assert!(matches!(active_app, AppSelectionCancel::Restore(prev) if prev.app_pid == 42));

    let non_s2s_device =
        cancel_policy_for_transition(state("device", "transcribe", true, 0), false, true);
    assert!(matches!(
        non_s2s_device,
        AppSelectionCancel::Restore(prev) if prev.audio_source == "device" && !prev.tts_enabled
    ));
}

#[test]
fn pending_cancel_survives_engine_loop_increment_and_blocks_engine_override() {
    let pending = PendingCancel {
        session: 9,
        min_engine: 2,
        policy: AppSelectionCancel::AwaitManualSelection,
    };
    assert!(!pending.matches(9, 1));
    assert!(pending.matches(9, 2));
    assert!(pending.matches(9, 3));
    assert!(!pending.matches(10, 3));

    let owner = Owner {
        id: 1,
        session: 9,
        engine: 2,
        renderer: 5,
    };
    assert!(should_keep_existing_owner(owner, 9, 2, 0));
    assert!(should_keep_existing_owner(owner, 9, 2, 5));
    assert!(!should_keep_existing_owner(owner, 9, 2, 6));
    assert!(!should_keep_existing_owner(owner, 9, 3, 0));
}
