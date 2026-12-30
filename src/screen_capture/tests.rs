use super::*;
use crate::win_gdi::{MemoryDc, OwnedGdiObject, SelectedObject, WindowDc};
use windows::Win32::Foundation::{COLORREF, POINT};

pub(super) fn bitmap() -> GdiCapture {
    let screen = WindowDc::get(None).unwrap();
    let dc = MemoryDc::create_compatible(Some(screen.raw())).unwrap();
    unsafe {
        let object =
            OwnedGdiObject::from_raw(CreateCompatibleBitmap(screen.raw(), 8, 8).into()).unwrap();
        let selected = SelectedObject::select(dc.raw(), object.raw()).unwrap();
        PatBlt(dc.raw(), 0, 0, 8, 8, WHITENESS).unwrap();
        assert!(SetPixelV(dc.raw(), 2, 3, COLORREF(0x0056_3412)).as_bool());
        assert!(GdiFlush().as_bool());
        drop(selected);
        GdiCapture {
            hbitmap: HBITMAP(object.into_raw().0),
            origin: (-6, -4),
            width: 8,
            height: 8,
        }
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn frozen_crops_and_colors_share_the_original_desktop_origin() {
    let capture = bitmap();
    let result = capture.crop(rect(-4, -1, 1, 3)).unwrap();
    assert_eq!(result.dimensions(), (5, 4));
    assert_eq!(result.get_pixel(0, 0).0, [0x12, 0x34, 0x56, 255]);
    assert_eq!(result.get_pixel(0, 1).0, [255; 4]);
    assert_eq!(capture.color_at(POINT { x: -4, y: -1 }).unwrap(), "#123456");
    assert_eq!(capture.color_at(POINT { x: 1, y: 3 }).unwrap(), "#FFFFFF");
    assert!(capture.color_at(POINT { x: 2, y: 3 }).is_err());
    assert!(capture.color_at(POINT { x: 1, y: -5 }).is_err());
    assert!(capture.color_at(POINT { x: i32::MAX, y: 0 }).is_err());
}

#[test]
fn invalid_regions_do_not_synthesize_pixels() {
    let capture = bitmap();
    for area in [
        rect(-7, -3, -1, 0),
        rect(-6, -5, 2, 4),
        rect(-6, -4, 3, 4),
        rect(-6, -4, 2, 5),
        rect(0, 0, 1, 0),
        rect(0, 0, -1, 1),
        rect(0, 0, i32::MAX, i32::MAX),
    ] {
        assert!(capture.crop(area).is_err(), "{area:?}");
    }
}

#[test]
fn foreground_clipping_retains_physical_coordinates() {
    let desktop = rect(-1920, -1080, 2560, 1440);
    for (window, visible) in [
        (
            rect(-1960, -1100, -50, -30),
            Some(rect(-1920, -1080, -50, -30)),
        ),
        (rect(-21, -37, 3010, 2000), Some(rect(-21, -37, 2560, 1440))),
        (rect(0, 0, 500, 500), Some(rect(0, 0, 500, 500))),
        (rect(-3300, 0, -1920, 80), None),
        (rect(2600, 50, 2900, 420), None),
        (rect(0, 10, 40, 10), None),
    ] {
        assert_eq!(readback::intersection(window, desktop), visible);
    }
}

#[test]
fn repeated_crops_read_pixels_without_leaking_gdi_objects() {
    let capture = bitmap();
    let area = rect(-6, -4, 2, 4);
    assert_eq!(
        capture.crop(area).unwrap().get_pixel(2, 3).0,
        [0x12, 0x34, 0x56, 255]
    );
    let before = gui_resources_snapshot().gdi_objects;
    for _ in 0..128 {
        let crop = capture.crop(area).unwrap();
        assert_eq!(crop.get_pixel(7, 7).0, [255; 4]);
    }
    let after = gui_resources_snapshot().gdi_objects;
    assert!(
        after < before + 64,
        "GDI objects grew from {before} to {after}"
    );
}

fn published() -> bool {
    crate::APP
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .screenshot_handle
        .is_some()
}

#[test]
fn a_published_capture_lives_exactly_as_long_as_its_overlay() {
    let seen = with_published_capture(bitmap(), published).unwrap();
    assert!(seen, "the overlay must see the capture");
    assert!(!published(), "the capture outlived its overlay");

    let panicked =
        std::panic::catch_unwind(|| with_published_capture(bitmap(), || panic!("overlay failed")));
    assert!(panicked.is_err());
    assert!(!published(), "a failed overlay kept the capture");
}
