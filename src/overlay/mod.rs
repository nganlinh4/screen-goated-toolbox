pub(crate) mod app_window_host;
pub mod auto_copy_badge; // Auto-copy notification badge
pub(crate) mod cached_dib;
pub(crate) mod component_removal;
pub(crate) mod composition_anchor;
pub(crate) mod compositor_policy;
pub(crate) mod compositor_process;
pub(crate) mod compositor_renderer;
pub mod computer_control; // "Điều khiển máy tính" — Gemini Live computer-control agent (probe)
pub mod continuous_mode; // Continuous mode for image/text presets (hold-to-activate)
pub(crate) mod creation_close;
mod creation_commands;
pub mod creation_delivery;
pub(crate) mod creation_error;
pub(crate) mod creation_file_dialogs;
mod creation_file_identity;
mod creation_identity;
pub mod creation_intent_journal;
mod creation_lifecycle;
mod creation_output;
mod creation_path;
pub mod creation_preview;
mod creation_preview_protocol;
pub(crate) mod creation_process;
pub mod creation_process_supervisor;
pub mod creation_progress;
pub mod creation_recovery;
pub mod creation_runtime;
pub mod creation_source;
mod creation_source_snapshot;
#[cfg(test)]
mod creation_submission_test;
pub(crate) mod display_placement;
pub mod generation_history;
pub(crate) mod image_capture_target;
pub mod image_continuous_mode; // Non-blocking image selection mode (right-click gestures)
pub mod image_to_svg;
pub mod input_history; // Persistent input history for arrow up/down navigation
pub(crate) mod magnifier;
pub(crate) mod presented_frame;
pub mod preset_wheel;
pub mod process;
pub mod prompt_dj;
pub mod recording;
pub(crate) mod region_handle;
pub(crate) mod renderer_activity;
pub(crate) mod renderer_supervisor;
pub mod result;
pub(crate) mod rounded_selection;
pub mod screen_record;
pub mod screen_translate;
pub mod selection;
mod selection_surface;
pub(crate) mod shell_policy;
pub(crate) mod status_compositor;
pub(crate) mod store_support;
pub mod text_input; // NEW MODULE
pub mod text_selection;
pub mod three_d_generator;
pub mod translation_gummy;
pub(crate) mod trusted_page;
pub mod tts_playground; // WRY mini-app TTS Playground
pub(crate) mod wake_event;
pub(crate) mod warm_start;
pub(crate) mod webview_reset;

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

static IS_BUSY_WITH_OVERLAY: AtomicBool = AtomicBool::new(false);
#[cfg(debug_assertions)]
static CAPTURE_ACTIVITY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(debug_assertions)]
fn mark_capture_activity() {
    let _ = CAPTURE_ACTIVITY.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |value| {
        Some(value.saturating_add(1))
    });
}

#[cfg(debug_assertions)]
pub(crate) fn capture_activity() -> u64 {
    CAPTURE_ACTIVITY.load(Ordering::SeqCst)
}

/// Canonical outer radius for selection, processing, and result boxes.
pub(crate) const BOX_CORNER_RADIUS_PHYSICAL_PX: f32 = 8.0;

pub fn is_busy() -> bool {
    IS_BUSY_WITH_OVERLAY.load(Ordering::SeqCst)
}

pub fn set_is_busy(busy: bool) {
    IS_BUSY_WITH_OVERLAY.store(busy, Ordering::SeqCst);
    #[cfg(debug_assertions)]
    if busy {
        mark_capture_activity();
    }
}

pub(crate) fn try_claim_capture() -> bool {
    if selection::is_selection_overlay_active() || image_continuous_mode::is_active() {
        return false;
    }
    try_claim_overlay()
}

// Internal lab operations use the same exclusion without recording a new
// user capture intent. Their ownership is tracked separately by the lab.
#[cfg(debug_assertions)]
pub(crate) fn try_claim_internal_capture() -> bool {
    if selection::is_selection_overlay_active() || image_continuous_mode::is_active() {
        return false;
    }
    IS_BUSY_WITH_OVERLAY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

pub(crate) fn try_claim_overlay() -> bool {
    let claimed = IS_BUSY_WITH_OVERLAY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok();
    #[cfg(debug_assertions)]
    if claimed {
        mark_capture_activity();
    }
    claimed
}

pub mod utils; // MASTER preset wheel
// realtime_overlay module removed (was old GDI-based, now using realtime_webview)
pub mod favorite_bubble; // Floating bubble for favorite presets
pub mod html_components; // Split HTML components (CSS/JS)
pub mod realtime_html; // HTML generation for realtime overlay
pub mod realtime_webview; // New WebView2-based with smooth scrolling
pub(crate) mod storage_files;
pub mod tray_popup; // Custom non-blocking tray popup menu
pub(crate) mod webview_cache;
pub(crate) mod webview_diagnostics;
pub(crate) mod webview_init;
pub(crate) mod webview_runtime;
pub mod window_selector;
pub(crate) mod window_slot;

pub use recording::{
    is_recording_overlay_active, show_recording_overlay, stop_recording_and_submit,
};
pub use selection::is_selection_overlay_active;
pub(crate) use selection::show_image_capture_overlay;
pub use text_selection::show_text_selection_tag;
// Use the new WebView2-based realtime overlay
/// Mutex to ensure only one WebView is being initialized at a time globally.
/// This prevents concurrent on-demand builds from exhausting WebView2 resources.
pub static GLOBAL_WEBVIEW_MUTEX: LazyLock<std::sync::Mutex<()>> =
    LazyLock::new(|| std::sync::Mutex::new(()));

// Templates shared with the recorder use the page formatter of their host.
pub(crate) use sgt_templates::packed_text_format as format_page;

// pub use crate::api::realtime_audio::show_realtime_overlay; // REMOVED - Incorrect path
pub use realtime_webview::{
    is_realtime_overlay_active, show_realtime_overlay, stop_realtime_overlay,
};

mod reset_cleanup;
pub(crate) use reset_cleanup::clear_all_app_data;

/// Check if we should use dark mode based on config.
/// Uses direct registry check for System theme to avoid crate overhead/crashes.
pub fn is_dark_mode() -> bool {
    let mode = {
        if let Ok(app) = crate::APP.lock() {
            app.config.theme_mode.clone()
        } else {
            crate::config::ThemeMode::Dark
        }
    };

    mode.is_dark()
}
