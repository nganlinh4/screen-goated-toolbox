use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex};

use super::data::AudioAppCandidate;
use super::selected_audio_app_candidate;
use crate::overlay::realtime_webview::state::{
    REALTIME_TTS_ENABLED, SELECTED_APP_NAME, SELECTED_APP_PID,
};

#[derive(Clone, Debug)]
pub(in crate::overlay::realtime_webview) struct PreviousCaptureState {
    pub(in crate::overlay::realtime_webview) audio_source: String,
    pub(in crate::overlay::realtime_webview) transcription_model: String,
    pub(in crate::overlay::realtime_webview) tts_enabled: bool,
    pub(in crate::overlay::realtime_webview) app_pid: u32,
    pub(super) app_name: String,
    pub(super) app_candidate: Option<AudioAppCandidate>,
}

#[derive(Clone, Debug)]
pub(super) enum AppSelectionCancel {
    AwaitManualSelection,
    DeviceLoopbackWithoutTts,
    Restore(Box<PreviousCaptureState>),
}

#[derive(Clone, Debug)]
pub(super) struct PendingCancel {
    pub(super) session: u64,
    pub(super) min_engine: u64,
    pub(super) policy: AppSelectionCancel,
}

impl PendingCancel {
    pub(super) fn matches(&self, session: u64, engine: u64) -> bool {
        self.session == session && engine >= self.min_engine
    }
}

static PENDING_CANCEL: LazyLock<Mutex<Option<PendingCancel>>> = LazyLock::new(|| Mutex::new(None));

pub(super) fn cancel_policy_for_transition(
    mut previous: PreviousCaptureState,
    previous_requires_app: bool,
    target_requires_app: bool,
) -> AppSelectionCancel {
    let previous_runnable =
        previous.audio_source != "device" || previous.app_pid > 0 || !previous_requires_app;
    if previous_runnable {
        if previous.audio_source == "device" && previous.app_pid == 0 {
            previous.tts_enabled = false;
        }
        AppSelectionCancel::Restore(Box::new(previous))
    } else {
        default_cancel_policy(target_requires_app)
    }
}

pub(super) fn default_cancel_policy(target_requires_app: bool) -> AppSelectionCancel {
    if target_requires_app {
        AppSelectionCancel::AwaitManualSelection
    } else {
        AppSelectionCancel::DeviceLoopbackWithoutTts
    }
}

/// Caller holds `REALTIME_SESSION_PUBLICATION`.
pub(in crate::overlay::realtime_webview) fn capture_previous_state_locked() -> PreviousCaptureState
{
    let config = crate::overlay::realtime_webview::controller::load_session_config();
    PreviousCaptureState {
        audio_source: config.audio_source,
        transcription_model: config.transcription_model,
        tts_enabled: REALTIME_TTS_ENABLED.load(Ordering::SeqCst),
        app_pid: SELECTED_APP_PID.load(Ordering::SeqCst),
        app_name: SELECTED_APP_NAME
            .lock()
            .map(|name| name.clone())
            .unwrap_or_default(),
        app_candidate: selected_audio_app_candidate(),
    }
}

/// Caller holds `REALTIME_SESSION_PUBLICATION`.
pub(in crate::overlay::realtime_webview) fn record_pending_cancel_locked(
    session: u64,
    min_engine: u64,
    previous: PreviousCaptureState,
    target_requires_app: bool,
) {
    let previous_requires_app =
        crate::model_config::is_gemini_live_s2s_model_id(&previous.transcription_model);
    let policy = cancel_policy_for_transition(previous, previous_requires_app, target_requires_app);
    *PENDING_CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingCancel {
        session,
        min_engine,
        policy,
    });
}

/// Caller holds `REALTIME_SESSION_PUBLICATION`.
pub(in crate::overlay::realtime_webview) fn clear_pending_cancel_locked() {
    *PENDING_CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub(super) fn peek_pending_cancel_locked(session: u64, engine: u64) -> Option<AppSelectionCancel> {
    PENDING_CANCEL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|pending| pending.matches(session, engine))
        .map(|pending| pending.policy.clone())
}

pub(super) fn matches_current_state(previous: &PreviousCaptureState) -> bool {
    let config = crate::overlay::realtime_webview::controller::load_session_config();
    config.audio_source == previous.audio_source
        && config.transcription_model == previous.transcription_model
        && REALTIME_TTS_ENABLED.load(Ordering::SeqCst) == previous.tts_enabled
        && SELECTED_APP_PID.load(Ordering::SeqCst) == previous.app_pid
}
