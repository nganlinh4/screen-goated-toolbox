//! Core logic: color picking, region capture, zoom, and magnification.

use super::*;

const ZOOM_STEP: f32 = 0.25;
const MIN_ZOOM: f32 = 1.0;
const MAX_ZOOM: f32 = 4.0;

pub(super) fn handle_color_pick(pt: POINT) {
    let color = crate::win_raii::lock_unpoisoned(&GESTURE_CAPTURE)
        .as_ref()
        .map(|capture| capture.image.color_at(pt));
    if let Some(result) = color {
        crate::overlay::image_capture_target::copy_color(result, HWND::default());
    }
}

pub(super) fn handle_region_capture(start_x: i32, start_y: i32, end_x: i32, end_y: i32) {
    let rect = RECT {
        left: start_x.min(end_x),
        top: start_y.min(end_y),
        right: start_x.max(end_x),
        bottom: start_y.max(end_y),
    };

    if (rect.right - rect.left) < 5 || (rect.bottom - rect.top) < 5 {
        return;
    }

    let captured = crate::win_raii::lock_unpoisoned(&GESTURE_CAPTURE)
        .as_ref()
        .map(|capture| (capture.image.crop(rect), capture.destination));
    if let Some((crop, destination)) = captured {
        // The current worker owns the gesture until the release message ends.
        let target = *crate::win_raii::lock_unpoisoned(&CAPTURE_TARGET);
        target.process_crop(crop, rect, destination);
    }
}

pub(super) fn handle_zoom(delta: i32, cursor: POINT) {
    let mut zoom = ZOOM_LEVEL.lock().unwrap();
    if delta > 0 {
        *zoom = (*zoom + ZOOM_STEP).min(MAX_ZOOM);
    } else {
        *zoom = (*zoom - ZOOM_STEP).max(MIN_ZOOM);
    }

    let z = *zoom;
    drop(zoom);

    if z > 1.01 {
        if !MAG_LEASE_HELD.load(Ordering::SeqCst) {
            if !crate::overlay::magnifier::acquire() {
                return;
            }
            MAG_LEASE_HELD.store(true, Ordering::SeqCst);
        }
        let (sw, sh, sx, sy) = unsafe {
            (
                GetSystemMetrics(SM_CXVIRTUALSCREEN) as f32,
                GetSystemMetrics(SM_CYVIRTUALSCREEN) as f32,
                GetSystemMetrics(SM_XVIRTUALSCREEN) as f32,
                GetSystemMetrics(SM_YVIRTUALSCREEN) as f32,
            )
        };

        let view_w = sw / z;
        let view_h = sh / z;

        let mut ox = cursor.x as f32 - view_w / 2.0;
        let mut oy = cursor.y as f32 - view_h / 2.0;

        ox = ox.max(sx).min(sx + sw - view_w);
        oy = oy.max(sy).min(sy + sh - view_h);

        crate::overlay::magnifier::set_fullscreen_transform(z, ox as i32, oy as i32);
    } else {
        reset_magnification();
    }
}

pub(super) fn reset_magnification() {
    *ZOOM_LEVEL.lock().unwrap() = 1.0;
    // Return the shared lease so the magnifier is balanced across overlays.
    if MAG_LEASE_HELD.swap(false, Ordering::SeqCst) {
        crate::overlay::magnifier::set_fullscreen_transform(1.0, 0, 0);
        crate::overlay::magnifier::release();
    }
}
