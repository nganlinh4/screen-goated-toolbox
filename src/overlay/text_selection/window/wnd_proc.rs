use super::super::html::{get_localized_badge_text, get_localized_image_badge_text};
use super::super::state::*;
use crate::APP;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(super) unsafe extern "system" fn tag_wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match message {
            WM_APP_SHOW => {
                let generation = wparam.0 as u64;
                if !SELECTION_LIFECYCLE.is_current(generation)
                    || !TEXT_BADGE_VISIBLE.load(Ordering::SeqCst)
                {
                    return LRESULT(0);
                }
                TEXT_BADGE_VISIBLE.store(true, Ordering::SeqCst);
                let _ = KillTimer(Some(hwnd), 1);
                let lang = current_language();
                let text =
                    get_localized_badge_text(&lang, crate::overlay::continuous_mode::is_active());
                crate::overlay::status_compositor::selection_show(cursor_rect(), text);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                LRESULT(0)
            }
            WM_APP_HIDE => {
                let generation = wparam.0 as u64;
                if !SELECTION_LIFECYCLE.is_current(generation) {
                    return LRESULT(0);
                }
                TEXT_BADGE_VISIBLE.store(false, Ordering::SeqCst);
                crate::overlay::status_compositor::selection_hide();
                let _ = SetTimer(Some(hwnd), 1, 150, None);
                LRESULT(0)
            }
            WM_APP_SHOW_IMAGE_BADGE => {
                if !image_badge_message_is_current(
                    true,
                    IMAGE_CONTINUOUS_BADGE_VISIBLE.load(Ordering::SeqCst),
                ) {
                    return LRESULT(0);
                }
                let _ = KillTimer(Some(hwnd), 2);
                let text = get_localized_image_badge_text(&current_language());
                crate::overlay::status_compositor::image_badge_show(cursor_rect(), text);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                LRESULT(0)
            }
            WM_APP_HIDE_IMAGE_BADGE => {
                if !image_badge_message_is_current(
                    false,
                    IMAGE_CONTINUOUS_BADGE_VISIBLE.load(Ordering::SeqCst),
                ) {
                    return LRESULT(0);
                }
                crate::overlay::status_compositor::image_badge_hide();
                let _ = SetTimer(Some(hwnd), 2, 150, None);
                LRESULT(0)
            }
            WM_APP_UPDATE_CONTINUOUS => {
                if TEXT_BADGE_VISIBLE.load(Ordering::SeqCst) {
                    let text = get_localized_badge_text(&current_language(), true);
                    crate::overlay::status_compositor::selection_update(false, text);
                }
                LRESULT(0)
            }
            WM_APP_RESTORE_AFTER_CAPTURE => {
                let _ = crate::overlay::status_compositor::set_selection_capture_visible(true);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == 1 => {
                let _ = KillTimer(Some(hwnd), 1);
                let initial = crate::win_raii::lock_unpoisoned(&INITIAL_TEXT_GLOBAL).clone();
                reset_ui_state(&initial);
                hide_controller_if_idle(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == 2 => {
                let _ = KillTimer(Some(hwnd), 2);
                hide_controller_if_idle(hwnd);
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = KillTimer(Some(hwnd), 1);
                let _ = KillTimer(Some(hwnd), 2);
                crate::overlay::status_compositor::selection_hide();
                crate::overlay::status_compositor::image_badge_hide();
                let _ = ShowWindow(hwnd, SW_HIDE);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }));
        result.unwrap_or_else(|_| DefWindowProcW(hwnd, message, wparam, lparam))
    }
}

fn image_badge_message_is_current(show: bool, desired_visible: bool) -> bool {
    show == desired_visible
}

fn current_language() -> String {
    APP.try_lock()
        .map(|app| app.config.ui_language.clone())
        .unwrap_or_else(|_| "en".to_string())
}

pub(super) fn cursor_rect() -> crate::overlay::status_compositor::protocol::PhysicalRect {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    let area = crate::overlay::display_placement::work_area_at_point(point);
    let scale = crate::overlay::display_placement::scale_at_point(point);
    let physical = |css: i32| (f64::from(css) * scale).round() as i32;
    let rect = area.near_point(
        point,
        physical(OFFSET_X),
        physical(OFFSET_Y),
        physical(BADGE_WIDTH),
        physical(BADGE_HEIGHT),
    );
    crate::overlay::status_compositor::physical_rect(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    )
}

fn hide_controller_if_idle(hwnd: HWND) {
    if !TEXT_BADGE_VISIBLE.load(Ordering::SeqCst)
        && !IMAGE_CONTINUOUS_BADGE_VISIBLE.load(Ordering::SeqCst)
    {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

#[cfg(test)]
mod image_badge_tests {
    use super::image_badge_message_is_current;

    #[test]
    fn stale_show_and_hide_do_not_override_current_visibility() {
        assert!(!image_badge_message_is_current(true, false));
        assert!(!image_badge_message_is_current(false, true));
        assert!(image_badge_message_is_current(true, true));
        assert!(image_badge_message_is_current(false, false));
    }
}
