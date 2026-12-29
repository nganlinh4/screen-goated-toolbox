// --- SCREEN RECORD WORKER MODULE ---
// Screen recording overlay with WebView interface.

pub(crate) mod bg_download;
mod close_show;
mod diagnostics;
mod embedded_assets;
mod failure_cause;
mod ipc;
pub(crate) use ipc::run_gt_narration_test_cli;
mod owned_file;
mod raw_video;
mod recording_journal;
mod runtime_paths;
mod shutdown;
mod startup_trace;
mod thumbnail;
mod webview_setup;
mod window_proc;
mod worker_activity;
mod worker_audio_decode;
mod worker_control;
mod worker_settings;

use crate::win_types::HwndWrapper;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
#[cfg(debug_assertions)]
use std::sync::OnceLock;
use std::sync::{LazyLock, Once};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub mod audio_engine;
pub mod audio_source_selection;
pub mod capture_border;
mod compatibility_capture;
mod d3d_interop;
pub mod engine;
pub mod gpu_export;
mod gpu_pipeline;
pub mod input_capture;
pub mod mf_audio;
mod mf_decode;
mod mf_encode;
pub mod native_export;
mod webcam_capture;
mod window_capture_eligibility;
mod window_responsiveness;
pub mod window_selection;

// Re-exports
use ipc::handle_ipc_command;
pub(crate) use thumbnail::capture_window_thumbnail;
pub(crate) use worker_control::run as run_worker;

// --- CONSTANTS ---
const WM_APP_SHOW: u32 = WM_USER + 110;
const WM_APP_TOGGLE: u32 = WM_USER + 111;
const WM_APP_RUN_SCRIPT: u32 = WM_USER + 112;
const WM_APP_UPDATE_SETTINGS: u32 = WM_USER + 113;
const EXTERNAL_AUDIO_CAPTURE_RESET_DELAY_MS: u64 = 7000;
/// Below this the editor's panels no longer fit.
const MIN_WINDOW_CSS_SIZE: (f64, f64) = (800.0, 500.0);

// --- STATE ---
static REGISTER_SR_CLASS: Once = Once::new();
static SR_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// Saved window rect before entering video fullscreen, to restore on exit.
static PRE_FULLSCREEN_RECT: std::sync::Mutex<Option<(i32, i32, i32, i32)>> =
    std::sync::Mutex::new(None);
static IS_WARMED_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static IS_INITIALIZING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn sr_hwnd() -> HWND {
    HWND(SR_HWND.load(std::sync::atomic::Ordering::Acquire) as *mut std::ffi::c_void)
}

pub(super) fn set_sr_hwnd(hwnd: HWND) {
    SR_HWND.store(hwnd.0 as isize, std::sync::atomic::Ordering::Release);
}

pub(super) fn mark_warmed_up() {
    IS_WARMED_UP.store(true, std::sync::atomic::Ordering::Release);
}

pub(super) fn is_initializing() -> bool {
    IS_INITIALIZING.load(std::sync::atomic::Ordering::Acquire)
}

pub(super) fn clear_window_state() {
    SR_HWND.store(0, std::sync::atomic::Ordering::Release);
    IS_WARMED_UP.store(false, std::sync::atomic::Ordering::Release);
    IS_INITIALIZING.store(false, std::sync::atomic::Ordering::Release);
}

thread_local! {
    static SR_WEBVIEW: std::cell::RefCell<Option<wry::WebView>> = const { std::cell::RefCell::new(None) };
    static SR_WEB_CONTEXT: std::cell::RefCell<Option<crate::overlay::webview_runtime::ManagedContext>> = const { std::cell::RefCell::new(None) };
}

pub static SERVER_PORT: LazyLock<std::sync::atomic::AtomicU16> =
    LazyLock::new(|| std::sync::atomic::AtomicU16::new(0));
/// Per-process secret gate token for the local media HTTP server. Minted once
/// when the server starts; required (via header or query param) on every
/// request so other processes / browser tabs cannot reach the server even
/// though it binds a scannable loopback port. Delivered to the frontend only
/// over the secure custom-IPC bridge (`get_media_server_port`).
pub static MEDIA_SERVER_TOKEN: LazyLock<std::sync::OnceLock<String>> =
    LazyLock::new(std::sync::OnceLock::new);
static PENDING_VIDEO_DROP_ACTIONS: LazyLock<std::sync::Mutex<Vec<VideoDropAction>>> =
    LazyLock::new(|| std::sync::Mutex::new(Vec::new()));
static PENDING_AUDIO_DROP_ACTIONS: LazyLock<std::sync::Mutex<Vec<AudioDropAction>>> =
    LazyLock::new(|| std::sync::Mutex::new(Vec::new()));
static PENDING_SUBTITLE_DROP_ACTIONS: LazyLock<std::sync::Mutex<Vec<SubtitleDropAction>>> =
    LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

#[derive(Clone, Debug, Serialize)]
pub(crate) struct AudioDropAction {
    pub path: String,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SubtitleDropAction {
    pub path: String,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct VideoDropAction {
    pub path: String,
    pub action: String,
}

#[cfg(debug_assertions)]
static REPO_ROOT_CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();

#[cfg(debug_assertions)]
fn is_repo_root(path: &Path) -> bool {
    path.join("Cargo.toml").exists()
        && path.join("screen-record").exists()
        && path.join("src").exists()
}

pub(crate) fn repo_root() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    {
        REPO_ROOT_CACHE
            .get_or_init(|| {
                let configured = PathBuf::from(std::env::var_os("SGT_RECORDER_DEV_ASSET_ROOT")?);
                if !configured.is_absolute() {
                    return None;
                }
                let root = configured.canonicalize().ok()?;
                is_repo_root(&root).then_some(root)
            })
            .clone()
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// Resolve the dist/public mirror pair for a relative cursor asset path.
/// Returns `[dist, public]` (dist first) — the read side returns the first
/// readable file and the write side updates all that exist, so this order is
/// the source of truth for both.
pub(crate) fn cursor_asset_target_paths(repo_root: &Path, rel: &str) -> [PathBuf; 2] {
    [
        repo_root
            .join("src")
            .join("overlay")
            .join("screen_record")
            .join("dist")
            .join(rel),
        repo_root.join("screen-record").join("public").join(rel),
    ]
}

/// Serve downloaded background images from the active recorder state root.
/// Path format: /bg-downloaded/{filename}  e.g. /bg-downloaded/warm-abstract.png
fn try_read_downloaded_bg(path: &str) -> Option<(Vec<u8>, &'static str)> {
    let rel = path.strip_prefix("/bg-downloaded/")?;
    let rel = rel.split(['?', '#']).next().unwrap_or(rel);
    let name = Path::new(rel);
    if name.components().count() != 1 || !embedded_assets::is_plain_relative_path(name) {
        return None;
    }
    let dir = runtime_paths::optional_local_data_dir()?
        .join("backgrounds")
        .canonicalize()
        .ok()?;
    let file_path = dir.join(name).canonicalize().ok()?;
    if file_path.parent() != Some(dir.as_path()) {
        return None;
    }
    let bytes = std::fs::read(&file_path).ok()?;
    let mime = if rel.ends_with(".jpg") || rel.ends_with(".jpeg") {
        "image/jpeg"
    } else if rel.ends_with(".webp") {
        "image/webp"
    } else if rel.ends_with(".svg") {
        "image/svg+xml"
    } else {
        "image/png"
    };
    Some((bytes, mime))
}

fn try_read_runtime_cursor_svg(path: &str) -> Option<Vec<u8>> {
    if !path.ends_with(".svg") {
        return None;
    }

    let rel = path.trim_start_matches('/');
    if rel.contains('\\') || !embedded_assets::is_plain_relative_path(Path::new(rel)) {
        return None;
    }
    if !(rel.starts_with("cursor-") || rel.starts_with("cursors/")) {
        return None;
    }

    let root = repo_root()?;
    let candidates = cursor_asset_target_paths(&root, rel);

    for candidate in candidates {
        if let Ok(bytes) = std::fs::read(&candidate) {
            return Some(bytes);
        }
    }
    None
}

#[derive(Deserialize)]
struct IpcRequest {
    id: String,
    cmd: String,
    #[serde(default)]
    args: serde_json::Value,
}

// --- HWND WRAPPER ---

fn wnd_http_response(
    status: u16,
    content_type: &str,
    body: Cow<'static, [u8]>,
) -> wry::http::Response<Cow<'static, [u8]>> {
    wry::http::Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .unwrap_or_else(|_| {
            wry::http::Response::builder()
                .status(500)
                .body(Cow::Borrowed(b"Internal Error".as_slice()))
                .unwrap()
        })
}

// --- PUBLIC API ---

pub fn show_screen_record() {
    startup_trace::log("worker-show-received");
    crate::log_info!("[ScreenRecord] show_screen_record requested");
    let capability = crate::runtime_support::require_webview2(
        crate::runtime_support::WebViewFeature::ScreenRecord,
    );
    if !capability.is_supported() {
        crate::log_info!("[ScreenRecord] WebView2 capability unavailable");
        crate::runtime_support::notify_capability_issue(&capability);
        return;
    }

    if close_show::defer_show_if_closing() {
        return;
    }

    if !IS_WARMED_UP.load(std::sync::atomic::Ordering::Acquire) {
        if !IS_INITIALIZING.swap(true, std::sync::atomic::Ordering::AcqRel) {
            let generation = close_show::begin_opening();
            crate::log_info!("[ScreenRecord] starting WebView thread");
            crate::bg_thread::spawn(move || unsafe {
                webview_setup::internal_create_sr_loop(generation);
            });
        }

        crate::bg_thread::spawn(|| {
            for _ in 0..100 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let hwnd = sr_hwnd();
                if IS_WARMED_UP.load(std::sync::atomic::Ordering::Acquire) && !hwnd.is_invalid() {
                    close_show::show_or_defer(|| unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_APP_SHOW, WPARAM(0), LPARAM(0));
                    });
                    return;
                }
            }
        });
        return;
    }

    let hwnd = sr_hwnd();
    if !hwnd.is_invalid() {
        close_show::show_or_defer(|| unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_SHOW, WPARAM(0), LPARAM(0));
        });
    }
}

pub(crate) fn is_screen_record_visible() -> bool {
    if close_show::is_closing() {
        return false;
    }
    let hwnd = sr_hwnd();
    IS_WARMED_UP.load(std::sync::atomic::Ordering::Acquire)
        && !hwnd.is_invalid()
        && unsafe { IsWindowVisible(hwnd).as_bool() }
}

/// A file the user dropped on the app is theirs to use: the page may play it.
pub fn queue_video_drop_action(path: String, action: String) {
    ipc::managed_files::grant_picked_file(Path::new(&path));
    PENDING_VIDEO_DROP_ACTIONS
        .lock()
        .unwrap()
        .push(VideoDropAction { path, action });
}

pub(crate) fn take_pending_video_drop_actions() -> Vec<VideoDropAction> {
    std::mem::take(&mut *PENDING_VIDEO_DROP_ACTIONS.lock().unwrap())
}

pub fn queue_audio_drop_action(path: String) {
    ipc::managed_files::grant_picked_file(Path::new(&path));
    PENDING_AUDIO_DROP_ACTIONS
        .lock()
        .unwrap()
        .push(AudioDropAction { path });
}

pub(crate) fn take_pending_audio_drop_actions() -> Vec<AudioDropAction> {
    std::mem::take(&mut *PENDING_AUDIO_DROP_ACTIONS.lock().unwrap())
}

pub fn queue_subtitle_drop_action(path: String) {
    PENDING_SUBTITLE_DROP_ACTIONS
        .lock()
        .unwrap()
        .push(SubtitleDropAction { path });
}

pub(crate) fn take_pending_subtitle_drop_actions() -> Vec<SubtitleDropAction> {
    std::mem::take(&mut *PENDING_SUBTITLE_DROP_ACTIONS.lock().unwrap())
}

pub fn toggle_recording() {
    let hwnd = sr_hwnd();
    unsafe {
        if hwnd.is_invalid() {
            show_screen_record();
        } else if IsWindowVisible(hwnd).as_bool() {
            let _ = PostMessageW(Some(hwnd), WM_APP_TOGGLE, WPARAM(0), LPARAM(0));
        } else {
            show_screen_record();
        }
    }
}

pub fn update_settings() {
    let hwnd = sr_hwnd();
    if !hwnd.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_UPDATE_SETTINGS, WPARAM(0), LPARAM(0));
        }
    }
}

/// The one way to run a script in the recorder WebView. The boxed script is
/// reclaimed when the post fails, so a closed window never leaks it.
pub fn post_script(script: String) -> bool {
    let hwnd = sr_hwnd();
    if hwnd.is_invalid() {
        return false;
    }
    unsafe {
        if let Err(error) = crate::win_raii::post_boxed(hwnd, WM_APP_RUN_SCRIPT, script) {
            println!("[ScreenRecord] script dispatch failed: {error:?}");
            return false;
        }
        true
    }
}

pub fn notify_external_audio_capture_released(reason: &str) {
    let reason = reason.to_string();
    println!("[ScreenRecord][MediaReset] scheduling after external audio capture: {reason}");
    crate::bg_thread::spawn(move || {
        let delay_ms = EXTERNAL_AUDIO_CAPTURE_RESET_DELAY_MS;
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        let reason_json = serde_json::to_string(&reason)
            .unwrap_or_else(|_| "\"external-audio-capture\"".to_string());
        println!("[ScreenRecord][MediaReset] dispatch reason={reason} delay_ms={delay_ms}");
        let _ = post_script(format!(
            "window.dispatchEvent(new CustomEvent('sr-reset-media-pipeline', {{ detail: {{ reason: {}, delayMs: {} }} }}));",
            reason_json, delay_ms
        ));
    });
}

/// Best-effort cleanup used before process exit or when the recorder UI is
/// closed while capture is still active.
pub fn cleanup_on_app_exit() {
    native_export::cancel_export();
    native_export::staging::clear_all();
    ipc::cancel_all_jobs();
    capture_border::hide_capture_border();
    shutdown::with_recording_cleanup(|| {
        compatibility_capture::abort();

        engine::SHOULD_STOP.store(true, std::sync::atomic::Ordering::SeqCst);
        engine::SHOULD_STOP_AUDIO.store(true, std::sync::atomic::Ordering::SeqCst);
        ipc::recording_state::release_recording_state();
        engine::ENCODER_ACTIVE.store(false, std::sync::atomic::Ordering::SeqCst);

        input_capture::stop_capture_and_drain();

        if let Some(control) = engine::ACTIVE_CAPTURE_CONTROL.lock().take() {
            control.stop();
        }
        if let Some(control) = engine::EXTERNAL_CAPTURE_CONTROL.lock().take() {
            let _ = control.stop();
        }
    });
}

fn push_settings_to_webview() {
    let (lang, theme_mode, project_limit, upload_limit, include_recordings) = {
        let app = crate::APP.lock().unwrap();
        (
            app.config.ui_language.clone(),
            app.config.theme_mode.clone(),
            app.config.max_screen_record_projects,
            app.config.max_screen_record_recent_uploads,
            app.config.auto_delete_recorded_projects,
        )
    };

    let theme_str = theme_mode.as_web_str();

    // Update window icon based on theme
    let hwnd = sr_hwnd();
    if !hwnd.is_invalid() {
        crate::gui::utils::set_window_icon(hwnd, theme_str == "dark");
    }

    SR_WEBVIEW.with(|wv| {
        if let Some(webview) = wv.borrow().as_ref() {
            let script = format!(
                "window.postMessage({{ type: 'sr-set-settings', theme: '{}', lang: '{}', projectLimit: {}, uploadLimit: {}, includeRecordedProjects: {include_recordings} }}, '*');",
                theme_str, lang, project_limit, upload_limit
            );
            let _ = webview.evaluate_script(&script);
        }
    });
}

#[cfg(test)]
#[path = "worker_source_tests.rs"]
mod worker_source_tests;
