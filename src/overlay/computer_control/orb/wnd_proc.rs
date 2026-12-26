//! Window procedure for the DComp orb. Receives cross-thread requests (show / hide /
//! run-script) posted from the runtime thread and drives the composition-hosted WebView2,
//! which it owns on this (the message-loop) thread: `ExecuteScript` for state, and mouse +
//! cursor forwarding (composition hosting delivers neither automatically).

use std::sync::atomic::Ordering;

use webview2_com::ExecuteScriptCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MOUSE_EVENT_KIND, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS, ICoreWebView2Controller,
    ICoreWebView2Controller3,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetForegroundWindow, HCURSOR, IsWindow, KillTimer, MA_ACTIVATE,
    MA_NOACTIVATE, PostQuitMessage, SW_HIDE, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_CLOSE,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER,
};
use windows::core::{HSTRING, Interface, PCWSTR};

use crate::overlay::composition_anchor;

use super::{
    HIDE_TIMER_ID, ORB_ACTIVITY, ORB_ANCHOR, ORB_COMP, ORB_TEXT_MODE, ORB_WEBVIEW, TOUCH_TIMER_ID,
    WM_APP_HIDE_ORB, WM_APP_ORB_PROCESS_FAILED, WM_APP_RUN_ORB_SCRIPT, WM_APP_SHOW_ORB,
    visibility_message_is_current,
};

pub(super) unsafe extern "system" fn orb_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        || unsafe { orb_wnd_proc_inner(hwnd, msg, wparam, lparam) },
    )
}

unsafe fn orb_wnd_proc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_APP_RUN_ORB_SCRIPT => {
                if let Some(script) = crate::win_raii::take_boxed::<String>(lparam) {
                    exec_script(&script);
                }
                LRESULT(0)
            }

            WM_APP_SHOW_ORB => {
                if visibility_message_is_current(wparam.0, true) {
                    handle_show(hwnd);
                }
                LRESULT(0)
            }

            WM_APP_HIDE_ORB => {
                if visibility_message_is_current(wparam.0, false) {
                    exec_script("window.cc&&window.cc.hide();");
                    // Let the fly-out animation play, then hide the window.
                    let _ = SetTimer(Some(hwnd), HIDE_TIMER_ID, 900, None);
                }
                LRESULT(0)
            }

            WM_TIMER => {
                if wparam.0 == HIDE_TIMER_ID {
                    let _ = KillTimer(Some(hwnd), HIDE_TIMER_ID);
                    put_away(hwnd);
                } else if wparam.0 == TOUCH_TIMER_ID
                    && let Some(script) = super::touch::tick(hwnd)
                {
                    exec_script(&script);
                }
                LRESULT(0)
            }

            // The user went to another window: the typing box closes and leaves them there.
            // A click beside the box arrives here too, because it goes to the app underneath.
            WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
                if ORB_TEXT_MODE.load(Ordering::SeqCst) {
                    exec_script("window.cc&&window.cc.closeCmd&&window.cc.closeCmd();");
                    super::ipc::leave_text_mode(hwnd);
                }
                LRESULT(0)
            }

            // Composition-hosted WebView2 receives no input automatically — forward it so the orb's
            // pointer/drag handlers fire. Only reaches here while `touch.rs` takes clicks.
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP => {
                match msg {
                    WM_LBUTTONDOWN => super::touch::set_pressed(true),
                    WM_LBUTTONUP => super::touch::set_pressed(false),
                    _ => {}
                }
                forward_mouse(msg, wparam, lparam);
                LRESULT(0)
            }

            // Apply the WebView's own cursor (grab / grabbing) — composition hosting won't do it for us.
            WM_SETCURSOR => {
                let mut handled = false;
                ORB_COMP.with(|c| {
                    if let Some(comp) = c.borrow().as_ref() {
                        let mut cur = HCURSOR::default();
                        if comp.Cursor(&mut cur).is_ok() && !cur.is_invalid() {
                            let _ = SetCursor(Some(cur));
                            handled = true;
                        }
                    }
                });
                if handled {
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }

            // Normally never activate (dragging mustn't steal focus); but while the command box is
            // open we WANT activation so the WebView's text input keeps real keyboard focus.
            WM_MOUSEACTIVATE => LRESULT(if ORB_TEXT_MODE.load(Ordering::SeqCst) {
                MA_ACTIVATE
            } else {
                MA_NOACTIVATE
            } as isize),

            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                handle_display_change(hwnd);
                LRESULT(0)
            }

            // A user close only hides the orb; the host stays warm for the next show.
            WM_CLOSE => {
                exec_script("window.cc&&window.cc.closeCmd&&window.cc.closeCmd();");
                put_away(hwnd);
                LRESULT(0)
            }

            // A dead WebView cannot recover in place: end this host so the window
            // thread's cleanup clears the warm state and restarts on demand.
            WM_APP_ORB_PROCESS_FAILED => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }

            WM_DESTROY => {
                super::ipc::end_text_mode(hwnd);
                PostQuitMessage(0);
                LRESULT(0)
            }

            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Hide the window and stop the page rendering until the next show.
unsafe fn put_away(hwnd: HWND) {
    super::ipc::end_text_mode(hwnd);
    super::touch::set_pressed(false);
    unsafe {
        let _ = KillTimer(Some(hwnd), TOUCH_TIMER_ID);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    set_page_awake(false);
}

fn set_page_awake(awake: bool) {
    ORB_ACTIVITY.with(|cell| {
        if let Some(activity) = cell.borrow().as_ref()
            && let Err(error) = activity.set_awake(awake)
        {
            crate::log_info!("[CCOrb] page visibility change failed awake={awake}: {error}");
        }
    });
}

/// Position, raise to topmost and show atomically without activation, only
/// restoring `foreground` if Windows unexpectedly moved it to the orb.
unsafe fn handle_show(hwnd: HWND) {
    unsafe {
        let foreground = GetForegroundWindow();
        let (vx, vy, vw, vh) = super::virtual_screen();

        let _ = KillTimer(Some(hwnd), HIDE_TIMER_ID);
        sync_webview_bounds(hwnd, vw, vh);
        set_page_awake(true);
        let _ = SetTimer(Some(hwnd), TOUCH_TIMER_ID, super::touch::TICK_MS, None);
        let _ = crate::overlay::shell_policy::show_topmost_noactivate(hwnd, vx, vy, vw, vh);

        exec_script(&format!(
            "{}{}window.cc&&window.cc.show();",
            super::placement::script(),
            super::super::host::lifecycle::current_state_script()
        ));

        if GetForegroundWindow() == hwnd
            && !foreground.0.is_null()
            && foreground != hwnd
            && IsWindow(Some(foreground)).as_bool()
        {
            let _ = SetForegroundWindow(foreground);
        }
    }
}

/// Keep the window covering the (possibly resized / rearranged) virtual desktop.
unsafe fn handle_display_change(hwnd: HWND) {
    unsafe {
        let (vx, vy, vw, vh) = super::virtual_screen();
        let _ = SetWindowPos(hwnd, None, vx, vy, vw, vh, SWP_NOZORDER | SWP_NOACTIVATE);
        sync_webview_bounds(hwnd, vw, vh);
    }
    exec_script(&super::placement::monitors_changed());
}

unsafe fn sync_webview_bounds(hwnd: HWND, vw: i32, vh: i32) {
    if let Err(error) = composition_anchor::resize(ORB_ANCHOR.get(), vw, vh) {
        crate::log_info!("[CCOrb] the anchor kept its size: {error:?}");
    }
    unsafe {
        ORB_COMP.with(|c| {
            if let Some(comp) = c.borrow().as_ref()
                && let Ok(controller) = comp.cast::<ICoreWebView2Controller>()
            {
                if let Ok(c3) = controller.cast::<ICoreWebView2Controller3>() {
                    let _ = c3.SetRasterizationScale(super::get_dpi_scale(hwnd));
                }
                let _ = controller.SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: vw,
                    bottom: vh,
                });
            }
        });
    }
}

/// Run a JS snippet on the orb WebView (no result needed → a no-op completion handler).
fn exec_script(js: &str) {
    ORB_WEBVIEW.with(|cell| {
        if let Some(webview) = cell.borrow().as_ref() {
            let hs = HSTRING::from(js);
            let handler = ExecuteScriptCompletedHandler::create(Box::new(|_code, _result| Ok(())));
            unsafe {
                let _ = webview.ExecuteScript(PCWSTR(hs.as_ptr()), &handler);
            }
        }
    });
}

/// Forward a Win32 mouse message to the composition controller. The WebView2 mouse-event-kind
/// constants are defined to equal the WM_* values, so the message id maps straight across.
fn forward_mouse(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    let vkeys = (wparam.0 & 0xFFFF) as i32;
    ORB_COMP.with(|c| {
        if let Some(comp) = c.borrow().as_ref() {
            unsafe {
                let _ = comp.SendMouseInput(
                    COREWEBVIEW2_MOUSE_EVENT_KIND(msg as i32),
                    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(vkeys),
                    0,
                    POINT { x, y },
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
        RegisterClassW, SendMessageW, WINDOW_EX_STYLE, WM_QUIT, WNDCLASSW, WS_POPUP,
    };
    use windows::core::w;

    #[test]
    fn process_failure_ends_the_host_loop_while_user_close_only_hides() {
        std::thread::spawn(|| unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("SGTComputerControlOrbProcFailureTest");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(orb_wnd_proc),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            });
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();

            SendMessageW(hwnd, WM_CLOSE, None, None);
            assert!(
                IsWindow(Some(hwnd)).as_bool(),
                "a user close must keep the host"
            );

            PostMessageW(Some(hwnd), WM_APP_ORB_PROCESS_FAILED, WPARAM(0), LPARAM(0)).unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut quit = false;
            while !quit && Instant::now() < deadline {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(
                quit,
                "the host message loop must end so cleanup can restart it"
            );
            assert!(!IsWindow(Some(hwnd)).as_bool());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn close_exits_text_mode_and_restores_noactivate() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };
        std::thread::spawn(|| unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("SGTComputerControlOrbTextModeCloseTest");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(orb_wnd_proc),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            });
            let hwnd = crate::overlay::shell_policy::create_window(
                WS_EX_TOOLWINDOW,
                class,
                w!(""),
                WS_POPUP,
                crate::overlay::shell_policy::OFFSCREEN_PARK_COORD,
                crate::overlay::shell_policy::OFFSCREEN_PARK_COORD,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();
            ORB_TEXT_MODE.store(true, Ordering::SeqCst);
            super::super::ORB_PREV_FG.store(1234, Ordering::SeqCst);

            SendMessageW(hwnd, WM_CLOSE, None, None);

            assert!(!ORB_TEXT_MODE.load(Ordering::SeqCst));
            assert_eq!(super::super::ORB_PREV_FG.load(Ordering::SeqCst), 0);
            assert_ne!(
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0,
                0
            );
            let _ = DestroyWindow(hwnd);
        })
        .join()
        .unwrap();
    }
}
