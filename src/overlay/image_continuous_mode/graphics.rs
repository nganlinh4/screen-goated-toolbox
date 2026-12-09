//! Graphics: screen capture, pixel manipulation, overlay rendering, and window proc.

use super::*;

mod clipped_render;
mod dirty_region;
#[cfg(test)]
mod render_tests;

use crate::overlay::rounded_selection::RoundedSelection;
use clipped_render::render_frozen_clip;
use dirty_region::{damaged_region, selection_rect};

// === GRAPHICS ===

pub(super) unsafe fn capture_screen_now() -> anyhow::Result<GdiCapture> {
    crate::screen_capture::capture_screen_fast()
}

/// Darken pixels by dim factor and set alpha to 0xFF.
/// inv_dim_256 = 256 - dim_alpha (256 = no dim, 0 = full black).
#[inline]
pub(crate) fn dim_pixels(pixels: &mut [u32], inv_dim_256: u32) {
    for px in pixels.iter_mut() {
        let v = *px;
        let r = (((v >> 16) & 0xFF) * inv_dim_256) >> 8;
        let g = (((v >> 8) & 0xFF) * inv_dim_256) >> 8;
        let b = ((v & 0xFF) * inv_dim_256) >> 8;
        *px = 0xFF000000 | (r << 16) | (g << 8) | b;
    }
}

/// Fix alpha to 0xFF (HBITMAP from BitBlt has alpha=0).
#[inline]
pub(crate) fn fix_alpha(pixels: &mut [u32]) {
    for px in pixels.iter_mut() {
        *px |= 0xFF000000;
    }
}

/// Render frozen frame with dim outside selection + SDF border.
/// All pixels end up alpha=0xFF (fully opaque overlay).
pub(crate) struct FrozenSelectionRender<'a> {
    pub pixels: &'a mut [u32],
    pub size: (i32, i32),
    pub selection: RECT,
    pub dim_alpha: u8,
}

pub(crate) fn render_frozen_with_selection(request: FrozenSelectionRender<'_>) {
    let FrozenSelectionRender {
        pixels,
        size: (w, h),
        selection,
        dim_alpha,
    } = request;
    let RECT {
        left,
        top,
        right,
        bottom,
    } = selection;
    let clear_l = left.max(0).min(w) as usize;
    let clear_r = right.max(0).min(w) as usize;
    let inv_dim = 256u32 - dim_alpha as u32;
    let dim_f = dim_alpha as f32 / 255.0;

    let rounded = RoundedSelection::new(left, top, right, bottom);
    let b_left = (left - 10).max(0);
    let b_right = (right + 10).min(w);
    let b_top_y = (top - 10).max(0);
    let b_bottom_y = (bottom + 10).min(h);
    let rad_int = rounded.corner_rows();
    let top_band_end = (top + rad_int).min(b_bottom_y);
    let bottom_band_start = (bottom - rad_int).max(top_band_end);
    let len = pixels.len();

    for y in 0..h {
        let row_start = (y * w) as usize;
        let row_end = (row_start + w as usize).min(len);
        let row = &mut pixels[row_start..row_end];

        if y < b_top_y || y >= b_bottom_y {
            // Far from selection: dim entire row
            dim_pixels(row, inv_dim);
        } else if y >= top_band_end && y < bottom_band_start {
            // Middle band: dim left/right, leave selection undimmed, draw border
            dim_pixels(&mut row[..clear_l], inv_dim);
            fix_alpha(&mut row[clear_l..clear_r]);
            for bx in 0..2usize {
                if clear_l + bx < row.len() {
                    row[clear_l + bx] = 0xFFFFFFFF;
                }
                if clear_r > bx && clear_r - 1 - bx < row.len() {
                    row[clear_r - 1 - bx] = 0xFFFFFFFF;
                }
            }
            dim_pixels(&mut row[clear_r..], inv_dim);
        } else {
            // Corner band: dim outside SDF zone, SDF per-pixel inside zone
            let b_l = b_left.max(0) as usize;
            let b_r = (b_right as usize).min(row.len());
            dim_pixels(&mut row[..b_l], inv_dim);
            for px_int in b_left..b_right {
                let xi = px_int as usize;
                if xi >= row.len() {
                    continue;
                }
                let (alpha_outer, border_alpha) = rounded.coverage(px_int, y);
                let pixel_dim = dim_f * (1.0 - alpha_outer);
                let inv_pd = 1.0 - pixel_dim;

                let v = row[xi];
                let r = ((v >> 16) & 0xFF) as f32;
                let g = ((v >> 8) & 0xFF) as f32;
                let b = (v & 0xFF) as f32;
                let dr = r * inv_pd;
                let dg = g * inv_pd;
                let db = b * inv_pd;

                let inv_ba = 1.0 - border_alpha;
                let fr = (dr * inv_ba + 255.0 * border_alpha) as u32;
                let fg = (dg * inv_ba + 255.0 * border_alpha) as u32;
                let fb = (db * inv_ba + 255.0 * border_alpha) as u32;
                row[xi] = 0xFF000000 | (fr.min(255) << 16) | (fg.min(255) << 8) | fb.min(255);
            }
            dim_pixels(&mut row[b_r..], inv_dim);
        }
    }
}

pub(super) unsafe fn sync_rect_overlay(hwnd: HWND) {
    unsafe {
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let sx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let sy = GetSystemMetrics(SM_YVIRTUALSCREEN);

        if w <= 0 || h <= 0 {
            return;
        }

        let dim_alpha = CURRENT_DIM_ALPHA.load(Ordering::Acquire);
        let is_dragging = GESTURE.is_dragging();
        let current_selection = is_dragging
            .then(|| {
                selection_rect(
                    (
                        START_X.load(Ordering::SeqCst),
                        START_Y.load(Ordering::SeqCst),
                    ),
                    (LAST_X.load(Ordering::SeqCst), LAST_Y.load(Ordering::SeqCst)),
                    (sx, sy),
                )
            })
            .flatten();

        // 1. Cache DIB section (avoid per-frame allocation of ~8MB)
        let mut dib = OVERLAY_DIB
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let previous = {
            let mut last = LAST_RENDERED
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match dib.ensure(w, h) {
                Some(true) => {
                    last.selection = None;
                    last.dim_alpha = u8::MAX;
                }
                Some(false) => {}
                None => return,
            }
            *last
        };

        if previous.dim_alpha == dim_alpha && previous.selection == current_selection {
            return;
        }

        let dirty = (previous.dim_alpha == dim_alpha)
            .then(|| damaged_region(previous.selection, current_selection, (w, h)))
            .flatten();

        // 2. Render into the cached DIB
        let Some(hdc_screen_guard) = crate::win_gdi::WindowDc::get(None) else {
            return;
        };
        let Some(mem_dc_guard) =
            crate::win_gdi::MemoryDc::create_compatible(Some(hdc_screen_guard.raw()))
        else {
            return;
        };
        let hdc_screen = hdc_screen_guard.raw();
        let mem_dc = mem_dc_guard.raw();
        let Some(_selected_bmp) =
            crate::win_gdi::SelectedObject::select(mem_dc, dib.bitmap().into())
        else {
            return;
        };

        let len = (w * h) as usize;
        let pixels_u32 = std::slice::from_raw_parts_mut(dib.bits().cast::<u32>(), len);

        // Restore either the damaged selection region or the whole frozen frame.
        let has_frozen = {
            let guard = crate::win_raii::lock_unpoisoned(&GESTURE_CAPTURE);
            if let Some(cap) = guard.as_ref()
                && let Some(hdc_src) = crate::win_gdi::MemoryDc::create_compatible(Some(mem_dc))
                && let Some(_selected_src) =
                    crate::win_gdi::SelectedObject::select(hdc_src.raw(), cap.image.hbitmap.into())
            {
                let copy = dirty.unwrap_or(RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                });
                let _ = BitBlt(
                    mem_dc,
                    copy.left,
                    copy.top,
                    copy.right - copy.left,
                    copy.bottom - copy.top,
                    Some(hdc_src.raw()),
                    copy.left,
                    copy.top,
                    SRCCOPY,
                );
                true
            } else {
                false
            }
        };

        if has_frozen && dim_alpha > 0 {
            if let Some(selection) = current_selection {
                if let Some(clip) = dirty {
                    render_frozen_clip(pixels_u32, (w, h), Some(selection), dim_alpha, clip);
                } else {
                    render_frozen_with_selection(FrozenSelectionRender {
                        pixels: pixels_u32,
                        size: (w, h),
                        selection,
                        dim_alpha,
                    });
                }
            } else if let Some(clip) = dirty {
                render_frozen_clip(pixels_u32, (w, h), None, dim_alpha, clip);
            } else {
                dim_pixels(pixels_u32, 256u32 - dim_alpha as u32);
            }
        } else {
            // No frozen frame: transparent overlay (original behavior)
            if dim_alpha > 0 {
                let alpha = dim_alpha as u32;
                pixels_u32.fill(alpha << 24);
            } else {
                pixels_u32.fill(0);
            }

            if GESTURE.is_dragging() {
                render_selection_border_transparent(pixels_u32, w, h, sx, sy, dim_alpha);
            }
        }

        // 3. Update the Layered Window
        let pt_src = POINT { x: 0, y: 0 };
        let size = SIZE { cx: w, cy: h };
        let pt_dst = POINT { x: sx, y: sy };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        let dirty_updated = if has_frozen && let Some(dirty) = dirty {
            let update = UPDATELAYEREDWINDOWINFO {
                cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                hdcDst: hdc_screen,
                pptDst: &pt_dst,
                psize: &size,
                hdcSrc: mem_dc,
                pptSrc: &pt_src,
                crKey: COLORREF(0),
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: &dirty,
            };
            UpdateLayeredWindowIndirect(hwnd, &update).as_bool()
        } else {
            false
        };
        if !dirty_updated {
            let _ = UpdateLayeredWindow(
                hwnd,
                Some(hdc_screen),
                Some(&pt_dst),
                Some(&size),
                Some(mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }

        {
            let mut last = LAST_RENDERED
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            last.selection = current_selection;
            last.dim_alpha = dim_alpha;
        }
    }
}

/// Renders the selection border on a transparent overlay (no frozen frame).
unsafe fn render_selection_border_transparent(
    pixels_u32: &mut [u32],
    w: i32,
    h: i32,
    sx: i32,
    sy: i32,
    dim_alpha: u8,
) {
    let s_x = START_X.load(Ordering::SeqCst);
    let s_y = START_Y.load(Ordering::SeqCst);
    let l_x = LAST_X.load(Ordering::SeqCst);
    let l_y = LAST_Y.load(Ordering::SeqCst);

    let left = s_x.min(l_x) - sx;
    let top = s_y.min(l_y) - sy;
    let right = s_x.max(l_x) - sx;
    let bottom = s_y.max(l_y) - sy;

    if (right - left).abs() > 0 && (bottom - top).abs() > 0 && dim_alpha > 0 {
        let clear_l = left.max(0).min(w);
        let clear_r = right.max(0).min(w);
        let clear_t = top.max(0).min(h);
        let clear_b = bottom.max(0).min(h);

        for y in clear_t..clear_b {
            let start = (y * w + clear_l) as usize;
            let end = (y * w + clear_r) as usize;
            if start < end && end <= pixels_u32.len() {
                pixels_u32[start..end].fill(0);
            }
        }

        let rounded = RoundedSelection::new(left, top, right, bottom);
        let b_left = (left - 10).max(0);
        let b_top = (top - 10).max(0);
        let b_right = (right + 10).min(w);
        let b_bottom = (bottom + 10).min(h);
        let rad_int = rounded.corner_rows();
        let top_band_end = (top + rad_int).min(b_bottom);
        let bottom_band_start = (bottom - rad_int).max(top_band_end);

        for py_int in b_top..b_bottom {
            let row_base = (py_int * w) as usize;
            if py_int >= top_band_end && py_int < bottom_band_start {
                let lb = left as usize;
                let rb = right as usize;
                if row_base + lb < pixels_u32.len() {
                    for x in 0..2 {
                        if row_base + lb + x < pixels_u32.len() {
                            pixels_u32[row_base + lb + x] = 0xFFFFFFFF;
                        }
                        if row_base + rb - 1 - x < pixels_u32.len() {
                            pixels_u32[row_base + rb - 1 - x] = 0xFFFFFFFF;
                        }
                    }
                }
                continue;
            }
            for px_int in b_left..b_right {
                let idx = row_base + px_int as usize;
                if idx >= pixels_u32.len() {
                    continue;
                }
                let (_, border_alpha) = rounded.coverage(px_int, py_int);
                if border_alpha > 0.001 {
                    let a = (border_alpha * 255.0) as u32;
                    let c = (border_alpha * 255.0) as u32;
                    pixels_u32[idx] = (a << 24) | (c << 16) | (c << 8) | c;
                }
            }
        }
    }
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
