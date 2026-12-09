//! Image Continuous Mode
//!
//! A non-blocking image selection mode that allows users to work normally while
//! being able to capture screen regions using right-click/drag gestures.

mod gesture;
mod graphics;
mod hooks;
mod lifecycle;
mod logic;
mod worker;

pub(crate) use graphics::{FrozenSelectionRender, dim_pixels, render_frozen_with_selection};

use crate::GdiCapture;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// === STATE ===

static IS_ACTIVE: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
static LIFECYCLE: LazyLock<Mutex<lifecycle::Lifecycle>> =
    LazyLock::new(|| Mutex::new(lifecycle::Lifecycle::default()));
static CAPTURE_TARGET: Mutex<crate::overlay::image_capture_target::ImageCaptureTarget> =
    Mutex::new(crate::overlay::image_capture_target::ImageCaptureTarget::Preset(0));
static TRIGGER_VK: AtomicU32 = AtomicU32::new(0);
static TRIGGER_ID: AtomicI32 = AtomicI32::new(0);
static HAS_RELEASED_SINCE_ACTIVATION: AtomicBool = AtomicBool::new(false);

// Gesture state
static GESTURE: gesture::Gesture = gesture::Gesture::new();
static DRAG_RENDER_PENDING: AtomicBool = AtomicBool::new(false);
static START_X: AtomicI32 = AtomicI32::new(0);
static START_Y: AtomicI32 = AtomicI32::new(0);
static LAST_X: AtomicI32 = AtomicI32::new(0);
static LAST_Y: AtomicI32 = AtomicI32::new(0);

// Animation State for Dim Screen
static CURRENT_DIM_ALPHA: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
const TARGET_DIM_ALPHA: u8 = 100;
const DIM_FADE_STEP: u8 = 20; // Fast fade (approx 5 frames @ 60fps)
const DIM_TIMER_ID: usize = 5;
const DRAG_RENDER_MESSAGE: u32 = WM_APP + 17;
const DRAG_CANCEL_MESSAGE: u32 = WM_APP + 18;
const GESTURE_BEGIN_MESSAGE: u32 = WM_APP + 19;
const GESTURE_END_MESSAGE: u32 = WM_APP + 20;
const GESTURE_ZOOM_MESSAGE: u32 = WM_APP + 21;

// Zoom state (while right is held + wheel)
static ZOOM_LEVEL: Mutex<f32> = Mutex::new(1.0);

// Per-gesture capture
struct CapturedGesture {
    image: GdiCapture,
    destination: crate::overlay::process::chain::AutoPasteDestination,
}
static GESTURE_CAPTURE: Mutex<Option<CapturedGesture>> = Mutex::new(None);

// Whether continuous mode holds a shared magnifier lease.
static MAG_LEASE_HELD: AtomicBool = AtomicBool::new(false);

// Cached overlay DIB section (avoid per-frame allocation — reused across renders)
static OVERLAY_DIB: Mutex<crate::overlay::cached_dib::CachedDib> =
    Mutex::new(crate::overlay::cached_dib::CachedDib::empty());
#[derive(Clone, Copy)]
struct LastRendered {
    selection: Option<RECT>,
    dim_alpha: u8,
}

static LAST_RENDERED: Mutex<LastRendered> = Mutex::new(LastRendered {
    selection: None,
    dim_alpha: 0,
});

fn reset_last_rendered() {
    let mut last = LAST_RENDERED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    last.selection = None;
    last.dim_alpha = 0;
}

// Window and Hook Handles (Managed by the thread)
static OVERLAY_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static RECT_OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);

// Hotkey tracking for exit
static HOTKEY_NAME: Mutex<String> = Mutex::new(String::new());

// === PUBLIC API ===

pub fn is_active() -> bool {
    IS_ACTIVE.load(Ordering::SeqCst)
}

pub fn enter(
    target: crate::overlay::image_capture_target::ImageCaptureTarget,
    hotkey_name: String,
    hotkey_id: i32,
) {
    let trigger_vk =
        crate::overlay::continuous_mode::get_current_hotkey_info().map_or(0, |(_, vk)| vk);
    let request = lifecycle::Request {
        target,
        hotkey_name,
        hotkey_id,
        trigger_vk,
    };
    let admission = {
        let mut state = LIFECYCLE.lock().unwrap();
        let admission = state.enter(request);
        if matches!(
            admission,
            lifecycle::Admission::Start(..) | lifecycle::Admission::Queued
        ) {
            IS_ACTIVE.store(true, Ordering::SeqCst);
        }
        admission
    };
    launch(admission);
}

pub fn exit() {
    if !IS_ACTIVE.load(Ordering::SeqCst) {
        return;
    }

    // If currently dragging, cancel the drag instead of exiting the mode.
    // A replacement waiting for the old owner is cancelled directly instead.
    let mut state = LIFECYCLE.lock().unwrap();
    if !state.running() {
        let thread_id = state.stop();
        IS_ACTIVE.store(false, Ordering::SeqCst);
        RUNNING.store(false, Ordering::SeqCst);
        wake_stopping(thread_id);
        return;
    }
    match GESTURE.cancel() {
        gesture::Cancel::Cancelled => {
            DRAG_RENDER_PENDING.store(false, Ordering::SeqCst);
            let hwnd = RECT_OVERLAY_HWND.load(Ordering::SeqCst);
            if hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd as *mut _)),
                        DRAG_CANCEL_MESSAGE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            crate::log_info!("[ImageContinuous] Drag cancelled via exit()");
            return;
        }
        gesture::Cancel::AlreadyCancelled => return,
        gesture::Cancel::Idle => {}
    }

    crate::log_info!("[ImageContinuous] Mode exit() called");

    let thread_id = state.stop();
    IS_ACTIVE.store(false, Ordering::SeqCst);
    RUNNING.store(false, Ordering::SeqCst);
    crate::overlay::text_selection::set_image_continuous_badge(false);
    wake_stopping(thread_id);
    drop(state);

    crate::log_info!("[ImageContinuous] Mode exited (Quit signal posted)");
}

fn wake_stopping(thread_id: Option<u32>) {
    if let Some(thread_id) = thread_id.filter(|id| *id != 0) {
        unsafe {
            if PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)).is_err() {
                let hwnd = RECT_OVERLAY_HWND.load(Ordering::SeqCst);
                if hwnd != 0 {
                    let _ =
                        PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

fn launch(admission: lifecycle::Admission) {
    match admission {
        lifecycle::Admission::Start(id, request) => {
            if std::thread::Builder::new()
                .name("image-continuous".into())
                .spawn(move || {
                    let result = std::panic::catch_unwind(|| worker::run(id, request));
                    // Read before `retire` clears it: whether capture had started.
                    let started = RUNNING.load(Ordering::SeqCst);
                    let failure = match result {
                        Ok(Ok(())) => None,
                        Ok(Err(step)) => Some(step),
                        Err(_) => Some("worker panic"),
                    };
                    retire(id, failure.map(|step| (step, started)));
                })
                .is_err()
            {
                retire(id, Some(("worker thread", false)));
            }
        }
        lifecycle::Admission::Exhausted => {
            IS_ACTIVE.store(false, Ordering::SeqCst);
            report_failure("session id space exhausted", false);
        }
        lifecycle::Admission::Queued | lifecycle::Admission::Ignored => {}
    }
}

/// `failure` is the step that failed and whether capture had started.
fn retire(id: u64, failure: Option<(&'static str, bool)>) {
    let (next, report) = {
        let mut state = LIFECYCLE.lock().unwrap();
        if !state.owns(id) {
            return;
        }
        let report = failure.filter(|_| state.live(id));
        RUNNING.store(false, Ordering::SeqCst);
        crate::overlay::text_selection::set_image_continuous_badge(false);
        let next = state.finish(id);
        if !matches!(next, lifecycle::Admission::Start(..)) {
            IS_ACTIVE.store(false, Ordering::SeqCst);
        }
        (next, report)
    };
    if let Some((step, started)) = report {
        report_failure(step, started);
    }
    launch(next);
}

/// A failed start and a session that ended by itself read differently; the
/// failed step goes to the log.
fn report_failure(step: &str, started: bool) {
    crate::log_info!("[ImageContinuous] capture mode failed at {step} (started={started})");
    let lang = crate::user_failure::ui_language();
    let locale = crate::gui::locale::LocaleText::get(&lang);
    let title = if started {
        locale.badge.image_continuous_stopped
    } else {
        locale.badge.image_continuous_start_failed
    };
    crate::overlay::auto_copy_badge::show_detailed_notification(
        title,
        locale.failure.other_hint,
        crate::overlay::auto_copy_badge::NotificationType::Error,
    );
}

pub fn get_target() -> crate::overlay::image_capture_target::ImageCaptureTarget {
    LIFECYCLE
        .lock()
        .unwrap()
        .desired_binding()
        .map_or_else(|| *CAPTURE_TARGET.lock().unwrap(), |(target, _, _)| target)
}

pub fn get_trigger_id() -> i32 {
    LIFECYCLE.lock().unwrap().desired_binding().map_or_else(
        || TRIGGER_ID.load(Ordering::SeqCst),
        |(_, trigger_id, _)| trigger_id,
    )
}

pub fn can_exit_now() -> bool {
    // We can exit if the hotkey was released at least once since we entered the mode.
    // This prevents the initial "hold" that activated the mode from immediately toggling it off.
    LIFECYCLE
        .lock()
        .unwrap()
        .desired_binding()
        .is_some_and(|(_, _, ready)| ready && HAS_RELEASED_SINCE_ACTIVATION.load(Ordering::SeqCst))
}
