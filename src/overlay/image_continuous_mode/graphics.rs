//! Continuous gesture window and frame requests.
use super::*;
use crate::overlay::selection_surface::Frame;

pub(super) fn sync_rect_overlay(hwnd: HWND) {
    let dim = CURRENT_DIM_ALPHA.load(Ordering::Acquire);
    let selection = (dim > 0 && GESTURE.is_dragging()).then(|| RECT {
        left: START_X.load(Ordering::SeqCst),
        top: START_Y.load(Ordering::SeqCst),
        right: LAST_X.load(Ordering::SeqCst),
        bottom: LAST_Y.load(Ordering::SeqCst),
    });
    SURFACE.draw(
        hwnd,
        Frame {
            selection,
            dim,
            opacity: 255,
            decorate: None,
        },
        |restore| {
            let capture = crate::win_raii::lock_unpoisoned(&GESTURE_CAPTURE);
            if let Some(source) = capture.as_ref() {
                restore(&source.image);
            }
        },
    );
}

pub(super) unsafe extern "system" fn rect_overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        || unsafe { rect_overlay_wnd_proc_inner(hwnd, msg, wparam, lparam) },
    )
}

unsafe fn rect_overlay_wnd_proc_inner(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if hooks::handle_deferred(msg, wparam, lparam) {
            return LRESULT(0);
        }
        match msg {
            WM_DISPLAYCHANGE => {
                GESTURE.cancel();
                hooks::restore_cancelled_gesture();
                LRESULT(0)
            }
            DRAG_CANCEL_MESSAGE => {
                hooks::restore_cancelled_gesture();
                LRESULT(0)
            }
            DRAG_RENDER_MESSAGE => {
                DRAG_RENDER_PENDING.store(false, Ordering::SeqCst);
                if GESTURE.is_dragging() {
                    let next = stepped_dim_alpha(
                        CURRENT_DIM_ALPHA.load(Ordering::Acquire),
                        TARGET_DIM_ALPHA,
                    );
                    CURRENT_DIM_ALPHA.store(next, Ordering::Release);
                    sync_rect_overlay(hwnd);
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == DIM_TIMER_ID {
                    let target = if GESTURE.is_dragging() {
                        TARGET_DIM_ALPHA
                    } else {
                        0
                    };
                    let current = CURRENT_DIM_ALPHA.load(Ordering::Acquire);
                    let next_alpha = stepped_dim_alpha(current, target);
                    let changed = next_alpha != current;
                    CURRENT_DIM_ALPHA.store(next_alpha, Ordering::Release);

                    if changed {
                        // The timer owns opacity animation only. Mouse movement posts an
                        // immediate coalesced render message instead of waiting for this tick.
                        sync_rect_overlay(hwnd);
                    } else {
                        let _ = KillTimer(Some(hwnd), DIM_TIMER_ID);
                        if !GESTURE.is_dragging() {
                            // Fade complete, not dragging — clean up.
                            let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                            if style & WS_EX_TRANSPARENT.0 as i32 == 0 {
                                SetWindowLongW(
                                    hwnd,
                                    GWL_EXSTYLE,
                                    style | WS_EX_TRANSPARENT.0 as i32,
                                );
                            }
                            *crate::win_raii::lock_unpoisoned(&GESTURE_CAPTURE) = None;
                        }
                    }
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn stepped_dim_alpha(current: u8, target: u8) -> u8 {
    if current < target {
        current.saturating_add(DIM_FADE_STEP).min(target)
    } else if current > target {
        current.saturating_sub(DIM_FADE_STEP).max(target)
    } else {
        current
    }
}
