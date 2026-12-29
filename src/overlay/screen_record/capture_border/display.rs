//! The yellow outline around a display recorded through desktop duplication.
//!
//! Graphics Capture draws the system's yellow border itself; desktop
//! duplication (used for fullscreen games) draws none, so this stands in for
//! it. Desktop duplication records everything on screen, so the outline must be
//! excluded from capture, and capture exclusion turns layered transparency
//! opaque (see `computer_control/orb/dcomp.rs`). A single see-through window
//! around the monitor would cover it with a solid box, so the outline is four
//! thin opaque strips, layered only so clicks pass through them.

use std::sync::Once;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::BORDER_PX;

// Amber close to the system capture border: RGB(255, 185, 0) → BGR.
const DISPLAY_BORDER_COLOR: COLORREF = COLORREF(0x00_00_B9_FF);

static REGISTER_STRIP_CLASS: Once = Once::new();
static STRIP_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static STRIP_SESSION: AtomicU64 = AtomicU64::new(0);

/// Show the outline around the monitor at these physical-pixel bounds.
pub(super) fn show(left: i32, top: i32, width: i32, height: i32) {
    hide();
    if width <= BORDER_PX * 2 || height <= BORDER_PX * 2 {
        return;
    }
    let session = STRIP_SESSION.fetch_add(1, Ordering::SeqCst) + 1;
    crate::bg_thread::spawn(move || {
        let strips = edge_strips(left, top, width, height);
        let Some(windows) = create_strips(&strips) else {
            return;
        };
        let thread_id = unsafe { GetCurrentThreadId() };
        STRIP_THREAD_ID.store(thread_id, Ordering::SeqCst);
        // A hide that arrived while the strips were being created wins.
        if STRIP_SESSION.load(Ordering::SeqCst) == session {
            run_message_loop();
        }
        let _ = STRIP_THREAD_ID.compare_exchange(thread_id, 0, Ordering::SeqCst, Ordering::SeqCst);
        for hwnd in windows {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    });
}

/// Remove the outline (no-op if none is shown).
pub(super) fn hide() {
    STRIP_SESSION.fetch_add(1, Ordering::SeqCst);
    let thread_id = STRIP_THREAD_ID.swap(0, Ordering::SeqCst);
    if thread_id != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

/// Top, bottom, left and right strips as (x, y, width, height), inside the
/// monitor so none of them spills onto a neighbouring display.
fn edge_strips(left: i32, top: i32, width: i32, height: i32) -> [(i32, i32, i32, i32); 4] {
    let bottom = top + height - BORDER_PX;
    let right = left + width - BORDER_PX;
    let side_height = height - BORDER_PX * 2;
    [
        (left, top, width, BORDER_PX),
        (left, bottom, width, BORDER_PX),
        (left, top + BORDER_PX, BORDER_PX, side_height),
        (right, top + BORDER_PX, BORDER_PX, side_height),
    ]
}

/// All four strips, shown, or none: a strip that can't be kept out of the
/// recording would put the outline into the video.
fn create_strips(strips: &[(i32, i32, i32, i32); 4]) -> Option<Vec<HWND>> {
    let hinstance = unsafe { GetModuleHandleW(None) }.ok()?;
    REGISTER_STRIP_CLASS.call_once(|| unsafe {
        let _ = RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(strip_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: windows::core::w!("SGTDisplayCaptureBorderClass"),
            hbrBackground: CreateSolidBrush(DISPLAY_BORDER_COLOR),
            ..Default::default()
        });
    });

    let mut windows = Vec::with_capacity(strips.len());
    for &(x, y, width, height) in strips {
        match create_strip(hinstance.into(), x, y, width, height) {
            Ok(hwnd) => windows.push(hwnd),
            Err(error) => {
                eprintln!("[CaptureBorder] display outline unavailable: {error}");
                for hwnd in windows {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                return None;
            }
        }
    }
    for &hwnd in &windows {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    Some(windows)
}

fn create_strip(
    hinstance: HINSTANCE,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> windows::core::Result<HWND> {
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            windows::core::w!("SGTDisplayCaptureBorderClass"),
            windows::core::w!(""),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinstance),
            None,
        )
        .and_then(crate::overlay::shell_policy::prepare)?;
        let kept_out_of_capture = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)
            .and_then(|()| SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE));
        if let Err(error) = kept_out_of_capture {
            let _ = DestroyWindow(hwnd);
            return Err(error);
        }
        Ok(hwnd)
    }
}

fn run_message_loop() {
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn strip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_frame_the_monitor_without_overlap_or_spill() {
        let strips = edge_strips(-1920, 0, 1920, 1080);
        let area: i32 = strips.iter().map(|&(_, _, w, h)| w * h).sum();
        let frame = 1920 * 1080 - (1920 - 2 * BORDER_PX) * (1080 - 2 * BORDER_PX);
        assert_eq!(area, frame);
        for (x, y, w, h) in strips {
            assert!(
                x >= -1920 && x + w <= 0,
                "strip leaves the monitor horizontally"
            );
            assert!(
                y >= 0 && y + h <= 1080,
                "strip leaves the monitor vertically"
            );
        }
    }
}
