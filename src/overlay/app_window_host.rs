//! Shared Win32 frame, chrome, resize, presentation, and message-loop helpers
//! for standalone borderless `WS_EX_APPWINDOW` WebView2 mini-app windows.

mod frame;
#[cfg(test)]
mod frame_tests;
mod grips;
mod saved_frame;
mod taskbar;

pub(crate) use frame::{Frame, Standing};

use std::sync::Once;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetClientRect, GetMessageW, GetWindowRect, HTBOTTOM,
    HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
    IDC_ARROW, IsIconic, LoadCursorW, MSG, RegisterClassW, SW_RESTORE, SW_SHOW,
    SetForegroundWindow, SetWindowTextW, ShowWindow, TranslateMessage, WM_DPICHANGED,
    WM_ERASEBKGND, WM_NCCALCSIZE, WM_SIZE, WNDCLASSW, WNDPROC, WS_EX_APPWINDOW, WS_MINIMIZEBOX,
    WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{HSTRING, PCWSTR};
use wry::Rect;

/// Register `class_name` once and create a hidden, resizable borderless
/// top-level application window (`WS_EX_APPWINDOW`).
pub(crate) unsafe fn create_borderless_window(
    register_once: &Once,
    class_name: PCWSTR,
    title: &str,
    rect: RECT,
    wnd_proc: WNDPROC,
) -> windows::core::Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        register_once.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: wnd_proc,
                hInstance: instance.into(),
                lpszClassName: class_name,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: HBRUSH(std::ptr::null_mut()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });
        let title_wide = HSTRING::from(title);
        CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name,
            PCWSTR(title_wide.as_ptr()),
            WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_SYSMENU,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

/// Apply Windows 11 rounded corners and optionally extend the DWM sheet across
/// the full client area for shadow/frame composition.
pub(crate) unsafe fn apply_rounded_chrome(hwnd: HWND, extend_frame: bool) {
    unsafe {
        let corner_pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const std::ffi::c_void,
            std::mem::size_of_val(&corner_pref) as u32,
        );
        if extend_frame {
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
    }
}

/// Sync the window icon to the active theme and update the native caption text.
/// Returns `true` when dark mode is active.
pub(crate) fn refresh_icon_and_title(hwnd: HWND, title: &str) -> bool {
    let is_dark = crate::overlay::is_dark_mode();
    crate::gui::utils::set_window_icon(hwnd, is_dark);
    let title_wide = HSTRING::from(title);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(title_wide.as_ptr()));
    }
    is_dark
}

/// Reveal and focus a standalone app window, calling `SW_RESTORE` only when
/// minimized so a maximized placement is preserved.
pub(crate) unsafe fn present_window(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
}

/// Handle frame messages common to every borderless mini-app host: background
/// erase suppression, zero non-client frame when `wparam != 0`, per-monitor DPI
/// suggestion application, and client-rect WebView resizing.
pub(crate) unsafe fn handle_frame_message(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    on_resize: impl FnOnce(),
) -> Option<LRESULT> {
    match msg {
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_NCCALCSIZE if wparam.0 != 0 => Some(LRESULT(0)),
        WM_DPICHANGED => {
            unsafe {
                crate::overlay::display_placement::apply_suggested_dpi_rect(hwnd, lparam);
            }
            Some(LRESULT(0))
        }
        WM_SIZE => {
            on_resize();
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// Fit `webview` to the window's current physical client rect (clamping
/// negative spans to `0`).
pub(crate) fn resize_webview(hwnd: HWND, webview: &wry::WebView) {
    unsafe {
        let mut rect = RECT::default();
        let _ = GetClientRect(hwnd, &mut rect);
        let width = (rect.right - rect.left).max(0) as u32;
        let height = (rect.bottom - rect.top).max(0) as u32;
        let _ = webview.set_bounds(Rect {
            position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(0, 0)),
            size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(width, height)),
        });
    }
}

/// Scale a logical resize-grip thickness (in 96-DPI pixels) to `hwnd`'s monitor.
pub(crate) fn scaled_border(hwnd: HWND, base_px: i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    (base_px.saturating_mul(dpi) + 48) / 96
}

/// Resolve `WM_NCHITTEST` resize edges against the extended DWM frame bounds.
pub(crate) unsafe fn resize_hit_test(hwnd: HWND, lparam: LPARAM, border: i32) -> LRESULT {
    unsafe {
        let x = lparam.0 as i16 as i32;
        let y = (lparam.0 >> 16) as i16 as i32;
        let mut frame = RECT::default();
        let _ = GetWindowRect(hwnd, &mut frame);
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        );
        LRESULT(hit_test_frame(frame, x, y, border) as isize)
    }
}

fn hit_test_frame(frame: RECT, x: i32, y: i32, border: i32) -> u32 {
    let left = frame.left + border;
    let right = frame.right - border;
    let top = frame.top + border;
    let bottom = frame.bottom - border;
    if y < top {
        return if x < left {
            HTTOPLEFT
        } else if x > right {
            HTTOPRIGHT
        } else {
            HTTOP
        };
    }
    if y > bottom {
        return if x < left {
            HTBOTTOMLEFT
        } else if x > right {
            HTBOTTOMRIGHT
        } else {
            HTBOTTOM
        };
    }
    if x < left {
        return HTLEFT;
    }
    if x > right {
        return HTRIGHT;
    }
    HTCLIENT
}

/// Pump Win32 thread messages until `WM_QUIT` (`0`) or a `GetMessageW` failure (`-1`).
pub(crate) unsafe fn pump_message_loop() {
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_frame_classifies_corners_edges_and_client_area() {
        let frame = RECT {
            left: 100,
            top: 200,
            right: 500,
            bottom: 600,
        };
        assert_eq!(hit_test_frame(frame, 102, 202, 7), HTTOPLEFT);
        assert_eq!(hit_test_frame(frame, 300, 202, 7), HTTOP);
        assert_eq!(hit_test_frame(frame, 498, 202, 7), HTTOPRIGHT);
        assert_eq!(hit_test_frame(frame, 102, 400, 7), HTLEFT);
        assert_eq!(hit_test_frame(frame, 300, 400, 7), HTCLIENT);
        assert_eq!(hit_test_frame(frame, 498, 400, 7), HTRIGHT);
        assert_eq!(hit_test_frame(frame, 102, 598, 7), HTBOTTOMLEFT);
        assert_eq!(hit_test_frame(frame, 300, 598, 7), HTBOTTOM);
        assert_eq!(hit_test_frame(frame, 498, 598, 7), HTBOTTOMRIGHT);
    }
}
