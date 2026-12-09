// --- SELECTION STATE ---
// Thread-local overlay session state, cross-thread atomics, and constants for
// the selection overlay.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use windows::Win32::Foundation::{HWND, POINT, RECT};

// --- ABORT SIGNAL ---
pub static SELECTION_ABORT_SIGNAL: LazyLock<Arc<AtomicBool>> =
    LazyLock::new(|| Arc::new(AtomicBool::new(false)));
pub(super) static CAPTURE_TARGET: LazyLock<
    Mutex<(
        crate::overlay::image_capture_target::ImageCaptureTarget,
        crate::overlay::process::chain::AutoPasteDestination,
    )>,
> = LazyLock::new(|| {
    Mutex::new((
        Default::default(),
        crate::overlay::process::chain::AutoPasteDestination::External(None),
    ))
});

// Whether this selection session holds a shared magnifier lease.
pub static MAG_LEASE_HELD: AtomicBool = AtomicBool::new(false);

// --- CONFIGURATION CONSTANTS ---
pub const FADE_TIMER_ID: usize = 2;
pub const TARGET_OPACITY: u8 = 120;
pub const FADE_IN_STEP: u8 = 40;
pub const FADE_OUT_STEP: u8 = 12;

// --- ZOOM CONSTANTS ---
pub const ZOOM_STEP: f32 = 0.25;
pub const MIN_ZOOM: f32 = 1.0;
pub const MAX_ZOOM: f32 = 4.0;
pub const ZOOM_TIMER_ID: usize = 3;
pub const CONTINUOUS_CHECK_TIMER_ID: usize = 4;

// --- CROSS-THREAD STATE ---
pub static SELECTION_OVERLAY_ACTIVE: AtomicBool = AtomicBool::new(false);
static SELECTION_OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);

// --- CONTINUOUS MODE HOTKEY TRACKING ---
/// Virtual key of the hotkey that opened the selection; 0 when untracked.
/// Written by the overlay thread and read by the keyboard hook.
pub static TRIGGER_VK_CODE: AtomicU32 = AtomicU32::new(0);
pub static IS_HOTKEY_HELD: AtomicBool = AtomicBool::new(false);
pub static CONTINUOUS_ACTIVATED_THIS_SESSION: AtomicBool = AtomicBool::new(false);
pub static HOLD_DETECTED_THIS_SESSION: AtomicBool = AtomicBool::new(false);

// --- CACHED BACK BUFFER ---
pub static CACHED_DIB: Mutex<crate::overlay::cached_dib::CachedDib> =
    Mutex::new(crate::overlay::cached_dib::CachedDib::empty());

/// UI-thread-only state for the active selection overlay message loop.
/// Stored in a `Cell` so nested Win32 callbacks cannot trigger borrow panics.
#[derive(Clone, Copy)]
pub(super) struct SessionState {
    pub current_hotkey_id: i32,
    pub start_pos: POINT,
    pub curr_pos: POINT,
    pub is_dragging: bool,
    pub is_selection_committed: bool,
    pub is_fading_out: bool,
    pub current_alpha: u8,
    pub fade_out_start_alpha: Option<u8>,
    pub zoom_level: f32,
    pub zoom_center_x: f32,
    pub zoom_center_y: f32,
    pub render_zoom: f32,
    pub render_center_x: f32,
    pub render_center_y: f32,
    pub is_right_dragging: bool,
    pub last_pan_pos: POINT,
    pub zoom_alpha_override: Option<u8>,
}

impl SessionState {
    const fn empty() -> Self {
        Self {
            current_hotkey_id: 0,
            start_pos: POINT { x: 0, y: 0 },
            curr_pos: POINT { x: 0, y: 0 },
            is_dragging: false,
            is_selection_committed: false,
            is_fading_out: false,
            current_alpha: 0,
            fade_out_start_alpha: None,
            zoom_level: 1.0,
            zoom_center_x: 0.0,
            zoom_center_y: 0.0,
            render_zoom: 1.0,
            render_center_x: 0.0,
            render_center_y: 0.0,
            is_right_dragging: false,
            last_pan_pos: POINT { x: 0, y: 0 },
            zoom_alpha_override: None,
        }
    }

    pub(super) fn for_session(hotkey_id: i32, initial_rect: Option<RECT>) -> Self {
        let mut state = Self {
            current_hotkey_id: hotkey_id,
            // Start at 1 to make the layered window hit-testable immediately.
            current_alpha: 1,
            ..Self::empty()
        };
        if let Some(rect) = initial_rect {
            state.start_pos = POINT {
                x: rect.left,
                y: rect.top,
            };
            state.curr_pos = POINT {
                x: rect.right,
                y: rect.bottom,
            };
            state.is_selection_committed = true;
        }
        state
    }

    pub(super) fn normalized_rect(self) -> RECT {
        RECT {
            left: self.start_pos.x.min(self.curr_pos.x),
            top: self.start_pos.y.min(self.curr_pos.y),
            right: self.start_pos.x.max(self.curr_pos.x),
            bottom: self.start_pos.y.max(self.curr_pos.y),
        }
    }
}

thread_local! {
    static SESSION: Cell<SessionState> = const { Cell::new(SessionState::empty()) };
}

pub(super) fn session() -> SessionState {
    SESSION.with(Cell::get)
}

pub(super) fn set_session(state: SessionState) {
    SESSION.with(|cell| cell.set(state));
}

pub(super) fn update_session<R>(update: impl FnOnce(&mut SessionState) -> R) -> R {
    SESSION.with(|cell| {
        let mut state = cell.get();
        let result = update(&mut state);
        cell.set(state);
        result
    })
}

pub(super) fn selection_hwnd() -> HWND {
    HWND(SELECTION_OVERLAY_HWND.load(Ordering::Acquire) as *mut c_void)
}

pub(super) fn set_selection_hwnd(hwnd: HWND) {
    SELECTION_OVERLAY_HWND.store(hwnd.0 as isize, Ordering::Release);
}

// --- HELPER FUNCTIONS ---

pub fn is_selection_overlay_active() -> bool {
    SELECTION_OVERLAY_ACTIVE.load(Ordering::SeqCst)
}

pub(super) fn capture_target() -> crate::overlay::image_capture_target::ImageCaptureTarget {
    capture_request().0
}

pub(super) fn capture_request() -> (
    crate::overlay::image_capture_target::ImageCaptureTarget,
    crate::overlay::process::chain::AutoPasteDestination,
) {
    CAPTURE_TARGET.lock().map(|target| *target).unwrap_or((
        Default::default(),
        crate::overlay::process::chain::AutoPasteDestination::External(None),
    ))
}
