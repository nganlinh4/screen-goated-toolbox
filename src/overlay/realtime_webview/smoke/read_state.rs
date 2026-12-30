//! DOM acceptance against the live transcription and translation cards.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use crate::overlay::realtime_webview::layout::CardRole;
use crate::overlay::realtime_webview::{controller, parent, state, supervisor, wndproc};

struct PendingProbe {
    id: u64,
    role: CardRole,
    matched: Option<bool>,
}

static NEXT_PROBE: AtomicU64 = AtomicU64::new(1);
static PENDING: Mutex<Option<PendingProbe>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();

pub(in crate::overlay::realtime_webview) fn handle_probe(role: CardRole, body: &str) -> bool {
    let Some((id, value)) = body
        .strip_prefix("smokeProbe:")
        .and_then(|s| s.split_once(':'))
    else {
        return false;
    };
    let mut pending = PENDING.lock().unwrap();
    if let Some(probe) = pending.as_mut()
        && probe.role == role
        && id.parse::<u64>() == Ok(probe.id)
        && probe.matched.is_none()
        && let Ok(matched) = value.parse()
    {
        probe.matched = Some(matched);
        ANSWERED.notify_one();
    }
    true
}

// Observe the card after the preceding commands, without returning any transcript.
fn expect_dom(phase: &str, role: CardRole, condition: &str) -> anyhow::Result<()> {
    let id = NEXT_PROBE.fetch_add(1, Ordering::Relaxed);
    *PENDING.lock().unwrap() = Some(PendingProbe {
        id,
        role,
        matched: None,
    });
    parent::run_script(
        Some(role),
        &format!("window.realtimePostMessage('smokeProbe:{id}:'+!!({condition}));"),
    );
    let (mut pending, _) = ANSWERED
        .wait_timeout_while(PENDING.lock().unwrap(), Duration::from_secs(8), |slot| {
            slot.as_ref().is_some_and(|probe| probe.matched.is_none())
        })
        .unwrap();
    let got = pending.take().and_then(|probe| probe.matched);
    crate::log_info!("[RealtimeSmoke] phase={phase} role={role:?} matched={got:?}");
    anyhow::ensure!(got.is_some(), "card DOM timed out at {phase}");
    anyhow::ensure!(got == Some(true), "card DOM mismatch at {phase}");
    Ok(())
}

pub(super) fn verify_transcript(phase: &str, expected: &str) -> bool {
    let expected = serde_json::to_string(expected).expect("serialize reference text");
    expect_dom(
        phase,
        CardRole::Transcription,
        &format!(
            "window.frameElement.checkVisibility({{visibilityProperty:true}}) &&
             content.offsetHeight > 0 && content.checkVisibility({{visibilityProperty:true}}) &&
             content.textContent === {expected}"
        ),
    )
    .is_ok()
}

pub(super) fn verify() -> bool {
    let result = verify_transitions();
    if let Err(error) = &result {
        crate::log_info!("[RealtimeReadSmoke] failed error={error:#}");
    }
    result.is_ok()
}

fn verify_transitions() -> anyhow::Result<()> {
    let mut scene = parent::scene_snapshot();
    scene.layout.translation = scene.layout.transcription;
    scene.layout.translation.y += scene.layout.transcription.height + 16;
    scene.layout.translation.visible = true;
    scene.settings.audio_source = "mic".into();
    let model_for_mode = |direct_speech: bool| {
        crate::model_config::realtime_transcription_model_options()
            .iter()
            .map(|(id, _)| *id)
            .find(|id| crate::model_config::is_gemini_live_s2s_model_id(id) == direct_speech)
            .ok_or_else(|| {
                anyhow::anyhow!("missing realtime model for direct_speech={direct_speech}")
            })
    };
    let direct = model_for_mode(true)?;
    state::REALTIME_TTS_ENABLED.store(false, Ordering::SeqCst);
    scene.tts_enabled = controller::reconcile_read_model(direct);
    scene.settings.transcription_model = direct.into();
    parent::replace_scene(scene.clone());
    expect_probe("direct-start", true, true)?;

    let transcription = model_for_mode(false)?;
    scene.tts_enabled = controller::reconcile_read_model(transcription);
    scene.settings.transcription_model = transcription.into();
    parent::replace_scene(scene);
    expect_probe("transcription-switch", true, false)?;

    unsafe {
        wndproc::realtime_wnd_proc(
            windows::Win32::Foundation::HWND::default(),
            crate::api::realtime_audio::WM_REALTIME_UPDATE,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(0),
        );
    }
    expect_probe("first-transcript-refresh", true, false)?;
    anyhow::ensure!(
        supervisor::restart_and_wait(Duration::from_secs(10)),
        "renderer restart failed"
    );
    expect_probe("renderer-restart", true, false)
}

fn expect_probe(phase: &str, enabled: bool, locked: bool) -> anyhow::Result<()> {
    expect_dom(
        phase,
        CardRole::Translation,
        &format!(
            "document.getElementById('speak-btn').classList.contains('active') === {enabled} &&
             document.getElementById('tts-toggle').classList.contains('on') === {enabled} &&
             document.getElementById('speak-btn').classList.contains('locked') === {locked}"
        ),
    )
}
