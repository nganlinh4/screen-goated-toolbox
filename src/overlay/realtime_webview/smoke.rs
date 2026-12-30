use std::sync::atomic::Ordering;
use std::time::Duration;

use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetSystemMetrics, IsWindowVisible, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};
use windows::core::{PCWSTR, w};

use super::layout::{CardRect, CardRole, CompositorLayout};
use super::protocol::{CardSettings, CardText, RealtimeScene};

mod read_state;

pub(super) fn handle_probe(role: CardRole, body: &str) -> bool {
    read_state::handle_probe(role, body)
}

pub(crate) fn run() -> i32 {
    super::controller::reset_runtime_for_new_session();
    if !super::supervisor::wait_until_ready(Duration::from_secs(8)) {
        crate::debug_log::log_debug("[RealtimeSmoke] status=failed reason=renderer_not_ready");
        return 1;
    }
    let mut scene = smoke_scene();
    scene.session_id = super::state::REALTIME_SESSION_ID.load(Ordering::SeqCst);
    super::parent::replace_scene(scene);
    if !(0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        unsafe {
            FindWindowW(w!("SGTRealtimeCompositorHost"), PCWSTR::null())
                .is_ok_and(|hwnd| IsWindowVisible(hwnd).as_bool())
        }
    }) {
        crate::debug_log::log_debug("[RealtimeSmoke] status=failed reason=first_scene_not_visible");
        return 1;
    }
    const START: &str = "Realtime compositor 🟢";
    const END: &str = "Realtime compositor 🟣";
    super::parent::update_text(
        CardRole::Transcription,
        CardText {
            committed: START.into(),
            draft: String::new(),
        },
    );
    for frame in 0..240 {
        super::parent::publish_text(
            CardRole::Transcription,
            if frame < 120 { START } else { END },
            &format!("frame {frame}"),
        );
        super::parent::update_volume((frame as f32 * 0.11).sin().abs());
        std::thread::sleep(Duration::from_millis(8));
    }
    let expected = format!("{END} frame 239");
    let streamed = read_state::verify_transcript("stream", &expected);
    if !super::supervisor::restart_and_wait(Duration::from_secs(10)) {
        crate::debug_log::log_debug("[RealtimeSmoke] status=failed reason=restart_not_ready");
        return 1;
    }
    let restored = read_state::verify_transcript("restore", &expected);
    let read_preserved = read_state::verify();
    super::parent::set_active(false);
    crate::debug_log::log_debug(&format!(
        "[RealtimeSmoke] status={} stream_visible={streamed} restart_restored={restored} read_preserved={read_preserved}",
        if streamed && restored && read_preserved {
            "passed"
        } else {
            "failed"
        }
    ));
    if streamed && restored && read_preserved {
        0
    } else {
        1
    }
}

fn smoke_scene() -> RealtimeScene {
    let (x, y, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        )
    };
    let card_width = 520.min(width.saturating_sub(80)).max(200);
    let card_height = 240.min(height.saturating_sub(80)).max(100);
    RealtimeScene {
        active: true,
        layout: CompositorLayout {
            transcription: CardRect {
                x: x + (width - card_width) / 2,
                y: y + (height - card_height) / 2,
                width: card_width,
                height: card_height,
                visible: true,
            },
            translation: CardRect::default(),
        },
        settings: CardSettings {
            audio_source: "device".to_string(),
            target_language: "English".to_string(),
            translation_model: "google-gtx".to_string(),
            transcription_model: "gemini".to_string(),
            transcription_language: "EN".to_string(),
            font_size: 24,
            custom_vocabulary: Vec::new(),
        },
        tts_speed: 100,
        translation_model: "google-gtx".to_string(),
        is_dark: crate::overlay::is_dark_mode(),
        ..Default::default()
    }
}
