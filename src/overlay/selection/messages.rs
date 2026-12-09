// --- SELECTION MESSAGES ---
// Window procedure and keyboard hook for selection overlay.

use super::render::{extract_crop_from_hbitmap, sync_layered_window_contents};
use super::state::*;
use crate::APP;
use crate::overlay::magnifier;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub unsafe extern "system" fn selection_hook_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { CallNextHookEx(None, code, wparam, lparam) },
        || unsafe {
            if code == HC_ACTION as i32 {
                let kbd = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
                if wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize {
                    if kbd.vkCode == VK_ESCAPE.0 as u32 {
                        crate::overlay::continuous_mode::deactivate();
                        SELECTION_ABORT_SIGNAL.store(true, Ordering::SeqCst);
                        let hwnd = selection_hwnd();
                        if !hwnd.is_invalid() {
                            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                        }
                        return LRESULT(1);
                    }
                    if kbd.vkCode == TRIGGER_VK_CODE.load(Ordering::SeqCst)
                        && !IS_HOTKEY_HELD.load(Ordering::SeqCst)
                    {
                        crate::overlay::continuous_mode::deactivate();
                        SELECTION_ABORT_SIGNAL.store(true, Ordering::SeqCst);
                        let hwnd = selection_hwnd();
                        if !hwnd.is_invalid() {
                            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                        }
                        return LRESULT(1);
                    }
                } else if (wparam.0 == WM_KEYUP as usize || wparam.0 == WM_SYSKEYUP as usize)
                    && kbd.vkCode == TRIGGER_VK_CODE.load(Ordering::SeqCst)
                {
                    IS_HOTKEY_HELD.store(false, Ordering::SeqCst);
                }
            }
            CallNextHookEx(None, code, wparam, lparam)
        },
    )
}

pub unsafe extern "system" fn selection_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        || unsafe { selection_wnd_proc_inner(hwnd, msg, wparam, lparam) },
    )
}

unsafe fn selection_wnd_proc_inner(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if let Some(result) = super::region_editor::message(hwnd, msg) {
            return result;
        }
        match msg {
            WM_DISPLAYCHANGE if super::draw_region::active() => {
                super::draw_region::begin();
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                if !session().is_fading_out {
                    let mut start = POINT::default();
                    let _ = GetCursorPos(&mut start);
                    update_session(|s| {
                        s.is_dragging = true;
                        s.start_pos = start;
                        s.curr_pos = start;
                    });
                    SetCapture(hwnd);
                    sync_layered_window_contents(hwnd);
                }
                LRESULT(0)
            }
            WM_RBUTTONDOWN => {
                let s = session();
                if !s.is_fading_out && s.zoom_level > 1.0 {
                    let mut pan = POINT::default();
                    let _ = GetCursorPos(&mut pan);
                    update_session(|s| {
                        s.is_right_dragging = true;
                        s.last_pan_pos = pan;
                    });
                    SetCapture(hwnd);
                    let _ = SetTimer(Some(hwnd), ZOOM_TIMER_ID, 16, None);
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                if update_session(|s| std::mem::replace(&mut s.is_right_dragging, false)) {
                    let _ = ReleaseCapture();
                }
                LRESULT(0)
            }
            WM_NCHITTEST => LRESULT(HTCLIENT as _),
            WM_MOUSEMOVE => {
                let s = session();
                if s.is_dragging {
                    let mut curr = s.curr_pos;
                    let _ = GetCursorPos(&mut curr);
                    update_session(|s| s.curr_pos = curr);
                    sync_layered_window_contents(hwnd);
                } else if s.is_right_dragging {
                    let mut curr_pan = POINT::default();
                    let _ = GetCursorPos(&mut curr_pan);
                    update_session(|s| {
                        let dx_screen = curr_pan.x - s.last_pan_pos.x;
                        let dy_screen = curr_pan.y - s.last_pan_pos.y;
                        s.last_pan_pos = curr_pan;

                        if s.render_zoom > 0.1 {
                            let sensitivity = 2.0;
                            let dx_source = (dx_screen as f32 / s.render_zoom) * sensitivity;
                            let dy_source = (dy_screen as f32 / s.render_zoom) * sensitivity;

                            s.zoom_center_x -= dx_source;
                            s.zoom_center_y -= dy_source;
                        }
                    });
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let s = session();
                if !s.is_fading_out && !s.is_dragging {
                    let delta = ((wparam.0 >> 16) as i16) as i32;
                    let mut cursor = POINT::default();
                    let _ = GetCursorPos(&mut cursor);

                    let zoom_level = update_session(|s| {
                        if delta > 0 {
                            s.zoom_level = (s.zoom_level + ZOOM_STEP).min(MAX_ZOOM);
                            s.zoom_center_x = cursor.x as f32;
                            s.zoom_center_y = cursor.y as f32;
                        } else if delta < 0 {
                            s.zoom_level = (s.zoom_level - ZOOM_STEP).max(MIN_ZOOM);
                        }

                        if s.render_center_x == 0.0 && s.render_center_y == 0.0 {
                            s.render_center_x = s.zoom_center_x;
                            s.render_center_y = s.zoom_center_y;
                        }
                        s.zoom_level
                    });

                    if zoom_level > 1.0
                        && !MAG_LEASE_HELD.load(Ordering::SeqCst)
                        && magnifier::acquire()
                    {
                        MAG_LEASE_HELD.store(true, Ordering::SeqCst);
                    }

                    let _ = SetTimer(Some(hwnd), ZOOM_TIMER_ID, 16, None);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let released = update_session(|s| {
                    if s.is_dragging {
                        s.is_dragging = false;
                        Some(s.normalized_rect())
                    } else {
                        None
                    }
                });
                if let Some(rect) = released {
                    let _ = ReleaseCapture();

                    let width = (rect.right - rect.left).abs();
                    let height = (rect.bottom - rect.top).abs();

                    if width <= 10 && height <= 10 {
                        if !super::draw_region::active() {
                            handle_color_picker(hwnd);
                        }
                        update_session(|s| s.is_fading_out = true);
                        reset_zoom();
                        let _ = SetTimer(Some(hwnd), FADE_TIMER_ID, 16, None);
                        return LRESULT(0);
                    }

                    if width > 10 && height > 10 {
                        // Keep the final outline frozen during the selection-to-processing
                        // handoff. The fade can repaint before the processing thread presents
                        // its first frame; removing the outline here would expose that gap.
                        update_session(|s| s.is_selection_committed = true);
                        if let Some(result) = handle_selection(hwnd, rect) {
                            return result;
                        }
                    } else {
                        let _ = SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                handle_timer(hwnd, wparam.0);
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                sync_layered_window_contents(hwnd);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CLOSE => {
                if !update_session(|s| std::mem::replace(&mut s.is_fading_out, true)) {
                    reset_zoom();
                    let _ = KillTimer(Some(hwnd), FADE_TIMER_ID);
                    let _ = KillTimer(Some(hwnd), ZOOM_TIMER_ID);
                    SetTimer(Some(hwnd), FADE_TIMER_ID, 16, None);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                // Reset magnification before closing
                if MAG_LEASE_HELD.swap(false, Ordering::SeqCst) {
                    magnifier::set_fullscreen_transform(1.0, 0, 0);
                    magnifier::release();
                }

                // Cleanup cached back buffer resources
                crate::overlay::cached_dib::with(&CACHED_DIB, |dib| dib.release());

                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Handle color picker click
unsafe fn handle_color_picker(hwnd: HWND) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);

        let hex_color = {
            let guard = crate::win_raii::lock_unpoisoned(&APP);
            if let Some(capture) = &guard.screenshot_handle {
                let Some(hdc_screen) = crate::win_gdi::WindowDc::get(None) else {
                    return;
                };
                let Some(hdc_mem) =
                    crate::win_gdi::MemoryDc::create_compatible(Some(hdc_screen.raw()))
                else {
                    return;
                };
                let Some(selected) =
                    crate::win_gdi::SelectedObject::select(hdc_mem.raw(), capture.hbitmap.into())
                else {
                    return;
                };

                let sx = GetSystemMetrics(SM_XVIRTUALSCREEN);
                let sy = GetSystemMetrics(SM_YVIRTUALSCREEN);
                let local_x = pt.x - sx;
                let local_y = pt.y - sy;

                let color = GetPixel(hdc_mem.raw(), local_x, local_y);
                drop((selected, hdc_mem, hdc_screen));

                let r = (color.0 & 0x000000FF) as u8;
                let g = ((color.0 & 0x0000FF00) >> 8) as u8;
                let b = ((color.0 & 0x00FF0000) >> 16) as u8;

                Some(format!("#{:02X}{:02X}{:02X}", r, g, b))
            } else {
                None
            }
        };

        if let Some(hex) = hex_color {
            crate::overlay::utils::copy_to_clipboard(&hex, hwnd);
            crate::overlay::auto_copy_badge::show_auto_copy_badge_text(&hex);
        }
    }
}

/// Handle selection completion
unsafe fn handle_selection(hwnd: HWND, rect: RECT) -> Option<LRESULT> {
    unsafe {
        if super::draw_region::commit(rect) {
            update_session(|s| s.is_fading_out = true);
            reset_zoom();
            let _ = SetTimer(Some(hwnd), FADE_TIMER_ID, 16, None);
            return Some(LRESULT(0));
        }
        let (target, destination) = capture_request();

        // For MASTER presets, show the preset wheel first
        let final_target = if target.is_master() {
            let mut cursor_pos = POINT::default();
            let _ = GetCursorPos(&mut cursor_pos);

            update_session(|s| s.zoom_alpha_override = Some(60));
            sync_layered_window_contents(hwnd);

            let selected =
                crate::overlay::preset_wheel::show_preset_wheel("image", None, cursor_pos);

            if let Some(index) = selected {
                crate::overlay::image_capture_target::ImageCaptureTarget::Preset(index)
            } else {
                update_session(|s| s.is_fading_out = true);
                SetTimer(Some(hwnd), FADE_TIMER_ID, 16, None);
                return Some(LRESULT(0));
            }
        } else {
            target
        };

        // CHECK FOR CONTINUOUS MODE ACTIVATION
        let is_held = {
            let trigger = TRIGGER_VK_CODE.load(Ordering::SeqCst);
            if trigger != 0 {
                (GetAsyncKeyState(trigger as i32) as u16 & 0x8000) != 0
            } else {
                false
            }
        };

        let held_detected = HOLD_DETECTED_THIS_SESSION.load(Ordering::SeqCst);

        if (is_held || held_detected) && !CONTINUOUS_ACTIVATED_THIS_SESSION.load(Ordering::SeqCst) {
            let mut hotkey_name = crate::overlay::continuous_mode::get_hotkey_name();
            if hotkey_name.is_empty() {
                hotkey_name = crate::overlay::continuous_mode::get_latest_hotkey_name();
            }

            crate::overlay::image_continuous_mode::enter(
                final_target,
                hotkey_name,
                session().current_hotkey_id,
            );

            update_session(|s| s.is_fading_out = true);
            let _ = SetTimer(Some(hwnd), FADE_TIMER_ID, 16, None);
        }

        let cropped_img = {
            let guard = APP.lock().unwrap();
            let capture = guard
                .screenshot_handle
                .as_ref()
                .expect("Screenshot handle missing");
            extract_crop_from_hbitmap(capture, rect)
        };
        final_target.process(cropped_img, rect, destination);

        if crate::overlay::image_continuous_mode::is_active() {
            update_session(|s| s.is_fading_out = true);
            let _ = SetTimer(Some(hwnd), FADE_TIMER_ID, 16, None);
            return Some(LRESULT(0));
        }

        if crate::overlay::continuous_mode::is_active() {
            update_session(|s| {
                s.is_selection_committed = false;
                s.start_pos = POINT::default();
                s.curr_pos = POINT::default();
                s.zoom_alpha_override = None;
            });
            sync_layered_window_contents(hwnd);
            return Some(LRESULT(0));
        }

        update_session(|s| s.is_fading_out = true);
        reset_zoom();
        let _ = SetTimer(Some(hwnd), FADE_TIMER_ID, 16, None);

        Some(LRESULT(0))
    }
}

/// Handle timer events
unsafe fn handle_timer(hwnd: HWND, timer_id: usize) {
    unsafe {
        if timer_id == ZOOM_TIMER_ID {
            handle_zoom_timer(hwnd);
        } else if timer_id == CONTINUOUS_CHECK_TIMER_ID {
            handle_continuous_check_timer(hwnd);
        } else if timer_id == FADE_TIMER_ID {
            handle_fade_timer(hwnd);
        }
    }
}

unsafe fn handle_zoom_timer(hwnd: HWND) {
    unsafe {
        let t = 0.4;
        let (changed, state) = update_session(|s| {
            let mut changed = false;

            let diff_zoom = s.zoom_level - s.render_zoom;
            if diff_zoom.abs() > 0.001 {
                s.render_zoom += diff_zoom * t;
                changed = true;
            } else {
                s.render_zoom = s.zoom_level;
            }

            let dx = s.zoom_center_x - s.render_center_x;
            let dy = s.zoom_center_y - s.render_center_y;

            if dx.abs() > 0.1 || dy.abs() > 0.1 {
                s.render_center_x += dx * t;
                s.render_center_y += dy * t;
                changed = true;
            } else {
                s.render_center_x = s.zoom_center_x;
                s.render_center_y = s.zoom_center_y;
            }
            (changed, *s)
        });

        // Apply Transform if Changed or Dragging
        if changed || state.is_right_dragging {
            if MAG_LEASE_HELD.load(Ordering::SeqCst) {
                if state.render_zoom > 1.01 {
                    let (screen_x, screen_y, screen_w, screen_h) =
                        crate::overlay::shell_policy::virtual_screen_rect();

                    let view_w = screen_w as f32 / state.render_zoom;
                    let view_h = screen_h as f32 / state.render_zoom;

                    let off_x = (state.render_center_x - view_w / 2.0)
                        .max(screen_x as f32)
                        .min((screen_x + screen_w) as f32 - view_w);
                    let off_y = (state.render_center_y - view_h / 2.0)
                        .max(screen_y as f32)
                        .min((screen_y + screen_h) as f32 - view_h);

                    magnifier::set_fullscreen_transform(
                        state.render_zoom,
                        off_x as i32,
                        off_y as i32,
                    );
                } else {
                    magnifier::set_fullscreen_transform(1.0, 0, 0);
                }
            }
            sync_layered_window_contents(hwnd);
        } else {
            let _ = KillTimer(Some(hwnd), ZOOM_TIMER_ID);
        }
    }
}

unsafe fn handle_continuous_check_timer(hwnd: HWND) {
    unsafe {
        // SYNC PHYSICAL KEY STATE
        let trigger = TRIGGER_VK_CODE.load(Ordering::SeqCst);
        if trigger != 0 {
            let is_physically_down = (GetAsyncKeyState(trigger as i32) as u16 & 0x8000) != 0;
            if !is_physically_down && IS_HOTKEY_HELD.load(Ordering::SeqCst) {
                IS_HOTKEY_HELD.store(false, Ordering::SeqCst);
            }
        }

        // Background Hold Detection
        if !CONTINUOUS_ACTIVATED_THIS_SESSION.load(Ordering::SeqCst) {
            let heartbeat = crate::overlay::continuous_mode::was_triggered_recently(1500);
            if heartbeat {
                HOLD_DETECTED_THIS_SESSION.store(true, Ordering::SeqCst);

                let target = capture_target();

                if !target.is_master() {
                    let mut hotkey_name = crate::overlay::continuous_mode::get_hotkey_name();
                    if hotkey_name.is_empty() {
                        hotkey_name = crate::overlay::continuous_mode::get_latest_hotkey_name();
                    }

                    crate::overlay::image_continuous_mode::enter(
                        target,
                        hotkey_name,
                        session().current_hotkey_id,
                    );

                    update_session(|s| s.is_fading_out = true);
                    let _ = SetTimer(Some(hwnd), FADE_TIMER_ID, 16, None);
                }
            }
        }
    }
}

unsafe fn handle_fade_timer(hwnd: HWND) {
    unsafe {
        enum FadeStep {
            Finish,
            Repaint,
            StopTimer,
        }
        let step = update_session(|s| {
            if s.is_fading_out {
                if s.fade_out_start_alpha.is_none() {
                    s.fade_out_start_alpha = Some(s.current_alpha);
                }
                if s.current_alpha > FADE_OUT_STEP {
                    s.current_alpha -= FADE_OUT_STEP;
                    FadeStep::Repaint
                } else {
                    s.current_alpha = 0;
                    FadeStep::Finish
                }
            } else if s.current_alpha < TARGET_OPACITY {
                s.current_alpha =
                    (s.current_alpha as u16 + FADE_IN_STEP as u16).min(TARGET_OPACITY as u16) as u8;
                FadeStep::Repaint
            } else {
                FadeStep::StopTimer
            }
        });
        match step {
            FadeStep::Finish => {
                let _ = KillTimer(Some(hwnd), FADE_TIMER_ID);
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
            }
            FadeStep::Repaint => sync_layered_window_contents(hwnd),
            FadeStep::StopTimer => {
                let _ = KillTimer(Some(hwnd), FADE_TIMER_ID);
            }
        }
    }
}

/// Restores the unzoomed view when this selection session holds a lease.
fn reset_zoom() {
    if MAG_LEASE_HELD.load(Ordering::SeqCst) {
        magnifier::set_fullscreen_transform(1.0, 0, 0);
    }
}
