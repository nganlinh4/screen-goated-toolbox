//! Parent-side lifecycle for the isolated realtime compositor.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::layout;
use super::protocol::{CardSettings, RealtimeScene};
use super::state::*;
use crate::APP;
use crate::api::realtime_audio::{RealtimeSessionPlan, start_realtime_transcription};

static PENDING_REALTIME_START: AtomicBool = AtomicBool::new(false);
static RELAY_STARTING: AtomicBool = AtomicBool::new(false);
static RELAY_READY: AtomicBool = AtomicBool::new(false);
static REGISTER_RELAY_CLASS: std::sync::Once = std::sync::Once::new();

fn session_transition_in_progress(pending_start: bool, stopping: bool) -> bool {
    pending_start || stopping
}

pub fn is_realtime_overlay_active() -> bool {
    if session_transition_in_progress(
        PENDING_REALTIME_START.load(Ordering::SeqCst),
        REALTIME_SESSION_STOPPING.load(Ordering::SeqCst),
    ) {
        return true;
    }
    IS_ACTIVE.load(Ordering::SeqCst)
}

pub fn stop_realtime_overlay() {
    PENDING_REALTIME_START.store(false, Ordering::SeqCst);
    super::controller::stop_runtime_flags();
    let hwnd = relay_hwnd();
    if hwnd.is_invalid() {
        finish_stop();
    } else {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_REALTIME_HIDE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn show_realtime_overlay() {
    let capability = crate::runtime_support::require_webview2(
        crate::runtime_support::WebViewFeature::RealtimeOverlay,
    );
    if !capability.is_supported() {
        crate::runtime_support::notify_capability_issue(&capability);
        return;
    }
    if IS_ACTIVE.load(Ordering::SeqCst) || REALTIME_SESSION_STOPPING.load(Ordering::SeqCst) {
        return;
    }
    PENDING_REALTIME_START.store(true, Ordering::SeqCst);
    ensure_relay();
    post_pending_start();
}

pub(super) fn request_close_from_renderer(session_id: u64) {
    let Some(tag) = renderer_close_tag(session_id) else {
        return;
    };
    let hwnd = relay_hwnd();
    if hwnd.is_invalid() {
        return;
    }
    if let Err(error) =
        unsafe { PostMessageW(Some(hwnd), WM_APP_REALTIME_HIDE, WPARAM(tag), LPARAM(0)) }
    {
        crate::log_info!("[RealtimeCompositor] could not post session close: {error}");
    }
}

fn renderer_close_tag(session_id: u64) -> Option<usize> {
    usize::try_from(session_id).ok().filter(|tag| *tag != 0)
}

pub(crate) fn run_child() -> anyhow::Result<()> {
    super::child::run()
}

fn ensure_relay() {
    if RELAY_READY.load(Ordering::SeqCst) || RELAY_STARTING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("sgt-realtime-parent".to_string())
        .spawn(run_relay_loop)
        .expect("failed to start realtime parent relay");
}

fn run_relay_loop() {
    unsafe {
        let instance = match GetModuleHandleW(None) {
            Ok(instance) => instance,
            Err(error) => {
                relay_failed(&format!("module handle unavailable: {error}"));
                return;
            }
        };
        let class_name = w!("SGTRealtimeParentRelay");
        REGISTER_RELAY_CLASS.call_once(|| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(relay_window_proc),
                hInstance: instance.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&class);
        });
        let hwnd = match CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!("SGT Realtime Relay"),
            WS_POPUP,
            -32_000,
            -32_000,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(error) => {
                relay_failed(&format!("window creation failed: {error}"));
                return;
            }
        };
        set_realtime_hwnd(hwnd);
        RELAY_READY.store(true, Ordering::SeqCst);
        RELAY_STARTING.store(false, Ordering::SeqCst);
        post_pending_start();

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        RELAY_READY.store(false, Ordering::SeqCst);
        RELAY_STARTING.store(false, Ordering::SeqCst);
        set_realtime_hwnd(HWND::default());
    }
}

unsafe extern "system" fn relay_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_APP_REALTIME_START {
            handle_start_overlay();
            return LRESULT(0);
        }
        super::wndproc::realtime_wnd_proc(hwnd, message, wparam, lparam)
    }
}

fn post_pending_start() {
    if !RELAY_READY.load(Ordering::SeqCst) {
        return;
    }
    if !PENDING_REALTIME_START.load(Ordering::SeqCst) {
        return;
    }
    let hwnd = relay_hwnd();
    if !hwnd.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_REALTIME_START, WPARAM(0), LPARAM(0));
        }
    }
}

fn relay_failed(reason: &str) {
    RELAY_STARTING.store(false, Ordering::SeqCst);
    PENDING_REALTIME_START.store(false, Ordering::SeqCst);
    crate::log_info!("[RealtimeCompositor] parent relay failed: {reason}");
}

fn relay_hwnd() -> HWND {
    realtime_hwnd()
}

fn handle_start_overlay() {
    if PENDING_REALTIME_START
        .compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    if IS_ACTIVE.load(Ordering::SeqCst) || REALTIME_SESSION_STOPPING.load(Ordering::SeqCst) {
        return;
    }
    let session_config = super::controller::load_session_config();
    let (translation_size, transcription_size) = {
        let app = APP.lock().unwrap();
        (
            app.config.realtime_translation_size,
            app.config.realtime_transcription_size,
        )
    };
    super::controller::reset_runtime_for_new_session();
    let target_language = resolve_target_language(&session_config.target_language);
    let mut active_config = session_config;
    active_config.target_language.clone_from(&target_language);
    super::controller::apply_session_config(&active_config);
    let has_translation = true;
    let (cursor, area) = crate::overlay::display_placement::cursor_work_area();
    let layout = initial_layout(
        area,
        crate::overlay::display_placement::scale_at_point(cursor),
        transcription_size,
        translation_size,
        has_translation,
    );
    MIC_VISIBLE.store(true, Ordering::SeqCst);
    TRANS_VISIBLE.store(has_translation, Ordering::SeqCst);
    let settings = CardSettings {
        audio_source: active_config.audio_source.clone(),
        target_language,
        translation_model: active_config.translation_model.clone(),
        transcription_model: active_config.transcription_model.clone(),
        transcription_language: active_config.transcription_language.to_uppercase(),
        font_size: active_config.font_size,
        custom_vocabulary: crate::api::realtime_audio::vocabulary_snapshot().1,
    };
    super::parent::replace_scene(RealtimeScene {
        session_id: REALTIME_SESSION_ID.load(Ordering::SeqCst),
        active: true,
        layout,
        settings,
        tts_enabled: REALTIME_TTS_ENABLED.load(Ordering::SeqCst),
        tts_speed: 100,
        translation_model: active_config.translation_model,
        is_dark: crate::overlay::is_dark_mode(),
        ..Default::default()
    });

    let hwnd = relay_hwnd();
    let translation_hwnd = has_translation.then_some(hwnd);
    start_realtime_transcription(
        RealtimeSessionPlan {
            audio_source: active_config.audio_source,
            target_language: active_config.target_language,
            has_translation,
        },
        current_stop_signal(),
        hwnd,
        translation_hwnd,
        REALTIME_STATE.clone(),
    );
}

fn resolve_target_language(configured: &str) -> String {
    if !configured.is_empty() {
        return configured.to_string();
    }
    "English".to_string()
}

/// Cards the user resized reopen exactly so; the default size is in CSS pixels
/// and looks equally big at every display scaling.
fn card_size(
    saved: (i32, i32),
    area: crate::overlay::display_placement::WorkArea,
    scale: f64,
) -> (i32, i32) {
    let default = crate::config::default_realtime_window_size();
    if saved == default {
        area.physical_size(f64::from(default.0), f64::from(default.1), scale)
    } else {
        saved
    }
}

fn initial_layout(
    area: crate::overlay::display_placement::WorkArea,
    scale: f64,
    transcription_size: (i32, i32),
    translation_size: (i32, i32),
    has_translation: bool,
) -> layout::CompositorLayout {
    {
        let transcription_size = card_size(transcription_size, area, scale);
        let translation_size = card_size(translation_size, area, scale);
        let gap = ((f64::from(GAP) * scale).round() as i32).min((area.width / 20).max(0));
        let transcription_width = transcription_size.0.clamp(1, area.width);
        let translation_width = translation_size.0.clamp(1, area.width);
        let (transcription_width, translation_width) =
            if has_translation && transcription_width + translation_width + gap > area.width {
                let available = (area.width - gap).max(2);
                let first = available / 2;
                (first, available - first)
            } else {
                (transcription_width, translation_width)
            };
        let total_width = if has_translation {
            transcription_width + translation_width + gap
        } else {
            transcription_width
        };
        let x = area.x + (area.width - total_width) / 2;
        let transcription_height = transcription_size.1.clamp(1, area.height);
        let translation_height = translation_size.1.clamp(1, area.height);
        let y = area.y + (area.height - transcription_height.max(translation_height)) / 2;
        layout::CompositorLayout {
            transcription: layout::CardRect {
                x,
                y,
                width: transcription_width,
                height: transcription_height,
                visible: true,
            },
            translation: layout::CardRect {
                x: x + transcription_width + gap,
                y,
                width: translation_width,
                height: translation_height,
                visible: has_translation,
            },
        }
    }
}

pub(super) fn finish_stop() {
    IS_ACTIVE.store(false, Ordering::SeqCst);
    REALTIME_SESSION_STOPPING.store(false, Ordering::SeqCst);
    super::parent::set_active(false);
}

#[cfg(test)]
mod tests {
    use super::{initial_layout, renderer_close_tag, session_transition_in_progress};
    use crate::overlay::display_placement::WorkArea;

    const FULL_HD: WorkArea = WorkArea {
        x: 0,
        y: 0,
        width: 1920,
        height: 1032,
    };

    #[test]
    fn renderer_close_never_uses_the_unscoped_stop_tag() {
        assert_eq!(renderer_close_tag(0), None);
        assert_eq!(renderer_close_tag(17), Some(17));
        if usize::BITS < u64::BITS {
            assert_eq!(renderer_close_tag(u64::MAX), None);
        }
    }

    #[test]
    fn pending_or_stopping_session_remains_available_to_the_toggle() {
        assert!(session_transition_in_progress(true, false));
        assert!(session_transition_in_progress(false, true));
        assert!(!session_transition_in_progress(false, false));
    }

    #[test]
    fn initial_layout_keeps_both_cards_in_one_compositor_coordinate_space() {
        let layout = initial_layout(FULL_HD, 1.0, (400, 300), (500, 250), true);
        assert_eq!(layout.translation.x - layout.transcription.x, 420);
        assert!(layout.transcription.visible);
        assert!(layout.translation.visible);
    }

    #[test]
    fn untouched_cards_scale_with_the_display_and_resized_ones_keep_their_size() {
        let default = crate::config::default_realtime_window_size();
        let layout = initial_layout(FULL_HD, 1.5, default, (500, 250), true);
        assert_eq!(
            (layout.transcription.width, layout.transcription.height),
            (default.0 * 3 / 2, default.1 * 3 / 2)
        );
        assert_eq!(
            (layout.translation.width, layout.translation.height),
            (500, 250)
        );
    }
}
