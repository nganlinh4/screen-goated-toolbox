//! The Computer Control "assistant orb" and the stage around it: a transparent window over
//! every monitor that hosts the living orb (`orb.html`) and everything the assistant writes
//! or draws (`../stage/page`).
//!
//! It is a `WS_EX_NOREDIRECTIONBITMAP` window composited via DirectComposition, hosting
//! WebView2 in *composition* mode (see `dcomp.rs`). It lets clicks through except on
//! buttons (`touch.rs`), and recorders and screen sharing can see it.
//!
//! The window runs on its own thread with a message loop (`window.rs`); other threads drive
//! it via `PostMessageW` custom messages (show / hide / run-script).

mod dcomp;
mod glyphs;
mod html;
mod ipc;
mod placement;
mod touch;
mod window;
mod wnd_proc;

use crate::overlay::computer_control::eyes::Area;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2CompositionController,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, WM_APP};

use crate::overlay::renderer_activity::RendererActivity;
use crate::win_raii::lock_unpoisoned;
pub(super) use placement::{avoid_point, restore_home};
use window::create_orb_window;

static ORB_HWND: AtomicIsize = AtomicIsize::new(0);
static ORB_WARMED_UP: AtomicBool = AtomicBool::new(false);
static ORB_INITIALIZING: AtomicBool = AtomicBool::new(false);
/// Desired visibility is independent of host readiness. This prevents a launch
/// canceled during WebView startup from surfacing several seconds later.
static ORB_SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Claims the single show message for the current visibility request.
static ORB_SHOW_POSTED: AtomicBool = AtomicBool::new(false);
/// Invalidates queued show/hide messages when the user toggles again before the
/// orb thread processes them.
static ORB_VISIBILITY_GENERATION: AtomicUsize = AtomicUsize::new(0);
static REGISTER_ORB_CLASS: Once = Once::new();

/// Set once the orb page has parsed + initialised (the `orbReady` IPC). `show_orb` waits
/// for this before revealing the window, so the first show never flashes the white default.
static ORB_PAGE_READY: AtomicBool = AtomicBool::new(false);

/// True while the command text box is open: the window is briefly made activatable so the
/// WebView's `<input>` can hold REAL keyboard focus (IME-capable — a key hook can't compose
/// Korean/Vietnamese). The window proc reads this to (de)activate; reset on dismiss.
static ORB_TEXT_MODE: AtomicBool = AtomicBool::new(false);
/// The window that had focus when the box opened, restored when it closes (so we hand focus
/// straight back and the agent's next action lands on the user's real window, not the orb).
static ORB_PREV_FG: AtomicIsize = AtomicIsize::new(0);

const WM_APP_SHOW_ORB: u32 = WM_APP + 60;
const WM_APP_HIDE_ORB: u32 = WM_APP + 61;
const WM_APP_RUN_ORB_SCRIPT: u32 = WM_APP + 62;
/// The WebView process died: destroy the host so the window thread exits and
/// its cleanup restarts the orb. Distinct from WM_CLOSE, which only hides.
const WM_APP_ORB_PROCESS_FAILED: u32 = WM_APP + 63;
/// A first start builds the browser's profile, which takes a few seconds.
const PAGE_READY_WITHIN: Duration = Duration::from_secs(20);
/// A page that dies again this soon would go on dying.
const DIES_FOR_GOOD_WITHIN: Duration = Duration::from_secs(30);
const HIDE_TIMER_ID: usize = 1;
/// Follows the pointer while the window is shown (see `touch.rs`).
const TOUCH_TIMER_ID: usize = 2;

thread_local! {
    /// The composition-hosted WebView (owned by the orb thread) — the `ExecuteScript` target.
    static ORB_WEBVIEW: RefCell<Option<ICoreWebView2>> = const { RefCell::new(None) };
    /// The composition controller — the window proc forwards mouse input + queries the cursor
    /// through it (composition-hosted WebView2 receives no input automatically).
    static ORB_COMP: RefCell<Option<ICoreWebView2CompositionController>> =
        const { RefCell::new(None) };
    /// The parent of the web view, kept off the screen.
    static ORB_ANCHOR: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// Lets the page render only while the orb is on screen.
    static ORB_ACTIVITY: RefCell<Option<RendererActivity>> = const { RefCell::new(None) };
}

fn get_dpi_scale(hwnd: HWND) -> f64 {
    let dpi = unsafe {
        if !hwnd.is_invalid() {
            let window_dpi = GetDpiForWindow(hwnd);
            if window_dpi != 0 {
                window_dpi
            } else {
                GetDpiForSystem()
            }
        } else {
            GetDpiForSystem()
        }
    };
    dpi.max(96) as f64 / 96.0
}

/// The bounding box of the whole virtual desktop `(x, y, w, h)` in physical px.
fn virtual_screen() -> (i32, i32, i32, i32) {
    crate::overlay::shell_policy::virtual_screen_rect()
}

fn valid_orb_hwnd() -> Option<HWND> {
    let v = ORB_HWND.load(Ordering::SeqCst);
    if v == 0 {
        return None;
    }
    let hwnd = HWND(v as *mut std::ffi::c_void);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            Some(hwnd)
        } else {
            ORB_HWND.store(0, Ordering::SeqCst);
            ORB_WARMED_UP.store(false, Ordering::SeqCst);
            ORB_PAGE_READY.store(false, Ordering::SeqCst);
            ORB_SHOW_POSTED.store(false, Ordering::SeqCst);
            None
        }
    }
}

/// Spawn the orb window thread if it is not already up (idempotent).
pub(super) fn ensure_started() {
    if ORB_WARMED_UP.load(Ordering::SeqCst) && valid_orb_hwnd().is_some() {
        return;
    }
    if !ORB_INITIALIZING.swap(true, Ordering::SeqCst) {
        ORB_PAGE_READY.store(false, Ordering::SeqCst);
        ORB_SHOW_POSTED.store(false, Ordering::SeqCst);
        std::thread::spawn(|| {
            if std::panic::catch_unwind(create_orb_window).is_err() {
                crate::log_info!("[CCOrb] host thread panicked during initialization");
                ORB_HWND.store(0, Ordering::SeqCst);
                ORB_WARMED_UP.store(false, Ordering::SeqCst);
                ORB_PAGE_READY.store(false, Ordering::SeqCst);
                ORB_SHOW_POSTED.store(false, Ordering::SeqCst);
                ORB_INITIALIZING.store(false, Ordering::SeqCst);
                ipc::reset_text_mode_state();
                touch::forget_page();
                host_failed("the orb host stopped during initialization");
            }
        });
    }
}

/// The host died while the orb is wanted: bring up another one, but not for
/// ever.
fn replace_host() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let before = lock_unpoisoned(&LAST).replace(Instant::now());
    if before.is_some_and(|at| at.elapsed() < DIES_FOR_GOOD_WITHIN) {
        host_failed("the orb page stopped working twice in a row");
        return;
    }
    ensure_started();
    watch_for_page();
}

/// End the session if the page never says that it is there.
fn watch_for_page() {
    static WATCHES: AtomicUsize = AtomicUsize::new(0);
    let watch = WATCHES.fetch_add(1, Ordering::SeqCst) + 1;
    let generation = ORB_VISIBILITY_GENERATION.load(Ordering::SeqCst);
    std::thread::spawn(move || {
        let started = Instant::now();
        while started.elapsed() < PAGE_READY_WITHIN {
            std::thread::sleep(Duration::from_millis(250));
            if ORB_PAGE_READY.load(Ordering::SeqCst)
                || WATCHES.load(Ordering::SeqCst) != watch
                || !visibility_message_is_current(generation, true)
            {
                return;
            }
        }
        host_failed("the orb page did not get ready in time");
        // The next session starts with a new host.
        if let Some(hwnd) = valid_orb_hwnd() {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_ORB_PROCESS_FAILED, WPARAM(0), LPARAM(0));
            }
        }
    });
}

/// The orb could not come up. A session waiting to show it would run
/// invisibly, so it is told why and stopped.
fn host_failed(detail: &str) {
    if ORB_SHOW_REQUESTED.load(Ordering::SeqCst) {
        super::notice::orb_unavailable(detail);
        super::lifecycle::stop_overlay();
    }
}

/// Show the orb (it flies in from the nearest screen edge). A cold host completes
/// the request from its `orbReady` IPC; a warmed host posts the show immediately.
pub(super) fn show_orb() {
    placement::begin();
    ORB_VISIBILITY_GENERATION.fetch_add(1, Ordering::SeqCst);
    ORB_SHOW_REQUESTED.store(true, Ordering::SeqCst);
    ORB_SHOW_POSTED.store(false, Ordering::SeqCst);
    ensure_started();
    post_show_if_ready(None);
    if !ORB_PAGE_READY.load(Ordering::SeqCst) {
        watch_for_page();
    }
}

/// Hide the orb (it flies out, then the window is hidden after the animation).
pub(super) fn hide_orb() {
    let generation = ORB_VISIBILITY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    ORB_SHOW_REQUESTED.store(false, Ordering::SeqCst);
    ORB_SHOW_POSTED.store(false, Ordering::SeqCst);
    if let Some(hwnd) = valid_orb_hwnd() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_HIDE_ORB, WPARAM(generation), LPARAM(0));
        }
    }
}

/// The page reports that it can paint: give a new page what the old one
/// showed, and complete a pending show.
pub(super) fn note_page_ready(hwnd: HWND) {
    if ORB_HWND.load(Ordering::SeqCst) != hwnd.0 as isize {
        return;
    }
    ORB_PAGE_READY.store(true, Ordering::SeqCst);
    super::stage::replay();
    post_show_if_ready(Some(hwnd));
}

fn post_show_if_ready(hwnd: Option<HWND>) {
    if !ORB_SHOW_REQUESTED.load(Ordering::SeqCst)
        || !ORB_PAGE_READY.load(Ordering::SeqCst)
        || ORB_SHOW_POSTED.swap(true, Ordering::SeqCst)
    {
        return;
    }
    let Some(hwnd) = hwnd.or_else(valid_orb_hwnd) else {
        ORB_SHOW_POSTED.store(false, Ordering::SeqCst);
        return;
    };
    let generation = ORB_VISIBILITY_GENERATION.load(Ordering::SeqCst);
    unsafe {
        if PostMessageW(Some(hwnd), WM_APP_SHOW_ORB, WPARAM(generation), LPARAM(0)).is_err() {
            ORB_SHOW_POSTED.store(false, Ordering::SeqCst);
        }
    }
}

pub(super) fn visibility_message_is_current(generation: usize, visible: bool) -> bool {
    visibility_message_matches(
        generation,
        ORB_VISIBILITY_GENERATION.load(Ordering::SeqCst),
        ORB_SHOW_REQUESTED.load(Ordering::SeqCst),
        visible,
    )
}

fn visibility_message_matches(
    message_generation: usize,
    current_generation: usize,
    requested_visible: bool,
    message_visible: bool,
) -> bool {
    message_generation == current_generation && requested_visible == message_visible
}

/// Run a JS snippet on the orb WebView from any thread (boxed string handed to the
/// window's message loop, which owns the WebView). Dropped silently if the orb is not up
/// yet — state is re-pushed on the next event.
pub(super) fn post_orb_script(script: String) {
    let Some(hwnd) = valid_orb_hwnd() else {
        return;
    };
    unsafe {
        let _ = crate::win_raii::post_boxed(hwnd, WM_APP_RUN_ORB_SCRIPT, script);
    }
}

/// Whether `window` is the one that the orb and the drawings are on.
pub(super) fn is_orb_window(window: HWND) -> bool {
    !window.is_invalid() && ORB_HWND.load(Ordering::SeqCst) == window.0 as isize
}

/// The page as the window loads it, to look at it in an ordinary browser.
#[cfg(test)]
pub(super) fn page() -> String {
    html::generate_orb_html()
}

// --- staying out of the way: the orb must not cover what the assistant works on ---
//
// Clicks pass through while the assistant acts, so this is only about what the user can
// see: the orb slides to the opposite corner, and glides home when the assistant rests.

/// The assistant uses the mouse now, or stopped. Effective before this returns.
pub(super) fn set_hands_at_work(on: bool) {
    touch::set_hands_at_work(valid_orb_hwnd(), on);
}

pub(super) fn hands_at_work() -> bool {
    touch::hands_at_work()
}

/// Desktop areas that the orb, its words and the drawings cover.
pub(super) fn covered() -> Vec<Area> {
    let Some(hwnd) = valid_orb_hwnd() else {
        return Vec::new();
    };
    let (left, top, _, _) = virtual_screen();
    touch::covered(get_dpi_scale(hwnd), (left, top))
}

/// Where on the desktop the assistant's own writing beside the orb lies: the
/// label and what is being said. Models would take it for part of the screen.
pub(super) fn own_writing() -> Vec<Area> {
    let Some(hwnd) = valid_orb_hwnd() else {
        return Vec::new();
    };
    let (left, top, _, _) = virtual_screen();
    let scale = get_dpi_scale(hwnd);
    [touch::label, touch::words]
        .into_iter()
        .filter_map(|area| area(scale, (left, top)))
        .collect()
}

/// Desktop pixels per page pixel, and the desktop position of the page's corner.
pub(super) fn page_frame() -> (f64, (i32, i32)) {
    let (left, top, _, _) = virtual_screen();
    let scale = get_dpi_scale(valid_orb_hwnd().unwrap_or_default());
    (scale, (left, top))
}

#[cfg(test)]
mod tests {
    use super::visibility_message_matches;

    #[test]
    fn stale_or_opposite_visibility_messages_are_rejected() {
        assert!(visibility_message_matches(7, 7, true, true));
        assert!(visibility_message_matches(8, 8, false, false));
        assert!(!visibility_message_matches(7, 8, true, true));
        assert!(!visibility_message_matches(8, 8, false, true));
        assert!(!visibility_message_matches(8, 8, true, false));
    }
}
