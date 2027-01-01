//! Local drag measurement. A generated bitmap and hidden window exercise the
//! normal DIB, shading and presentation code without taking a screenshot.
use super::state::{SURFACE, SessionState, set_session};
use crate::overlay::{cached_dib::CachedDib, shell_policy};
use crate::screen_capture::{GdiCapture, gui_resources_snapshot, with_published_capture};
use crate::win_gdi::{MemoryDc, OwnedGdiObject, SelectedObject, WindowDc};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

struct Hidden(HWND);
impl Drop for Hidden {
    fn drop(&mut self) {
        SURFACE.release();
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

fn bitmap(origin: (i32, i32), w: i32, h: i32) -> GdiCapture {
    let mut dib = CachedDib::empty();
    dib.ensure(w, h).unwrap();
    let screen = WindowDc::get(None).unwrap();
    let src = MemoryDc::create_compatible(Some(screen.raw())).unwrap();
    let dst = MemoryDc::create_compatible(Some(screen.raw())).unwrap();
    unsafe {
        let pixels =
            std::slice::from_raw_parts_mut(dib.bits().cast::<u32>(), w as usize * h as usize);
        for (y, row) in pixels.chunks_exact_mut(w as usize).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                let blue = if (x / 48 + y / 48) % 2 == 0 { 186 } else { 133 };
                *pixel = (((x * 255 / w as usize) as u32) << 16)
                    | (((y * 255 / h as usize) as u32) << 8)
                    | blue;
            }
        }
        let bmp =
            OwnedGdiObject::from_raw(CreateCompatibleBitmap(screen.raw(), w, h).into()).unwrap();
        let _source = SelectedObject::select(src.raw(), dib.bitmap().into()).unwrap();
        let selected = SelectedObject::select(dst.raw(), bmp.raw()).unwrap();
        BitBlt(dst.raw(), 0, 0, w, h, Some(src.raw()), 0, 0, SRCCOPY).unwrap();
        assert!(GdiFlush().as_bool());
        drop(selected);
        GdiCapture {
            hbitmap: HBITMAP(bmp.into_raw().0),
            origin,
            width: w,
            height: h,
        }
    }
}

#[test]
#[ignore = "isolated native offscreen capture selection timing"]
fn measure_frozen_selection_drag() {
    let root = crate::paths::runtime_state_root().expect("isolated profile");
    let (x, y, w, h) = shell_policy::virtual_screen_rect();
    assert!(w >= 800 && h >= 600);
    let window = Hidden(unsafe {
        shell_policy::create_window(
            WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    });
    let paint = |right, bottom, alpha| {
        let mut state = SessionState::for_session(0, None);
        state.start_pos = POINT {
            x: x + 40,
            y: y + 28,
        };
        state.curr_pos = POINT {
            x: x + right,
            y: y + bottom,
        };
        state.is_dragging = true;
        state.current_alpha = alpha;
        set_session(state);
        super::sync_layered_window_contents(window.0);
    };
    with_published_capture(bitmap((x, y), w, h), || {
        let mut measurements = String::new();
        paint(300, 150, 120);
        let start = gui_resources_snapshot().gdi_objects;
        for (name, width, height, fade) in [
            ("small", 290, 130, false),
            ("middle", w / 2, h / 2, false),
            ("large", w - 140, h - 140, false),
            ("fade", w - 140, h - 140, true),
        ] {
            paint(width, height, 120);
            let then = Instant::now();
            for i in 1..=6 {
                paint(
                    width + 7 * i,
                    height + 11 * i,
                    if fade { 120 - i as u8 * 10 } else { 120 },
                );
            }
            let ns = then.elapsed().as_nanos() / 6;
            let mut pixels = SURFACE.test_pixels();
            let hash = crate::crypto::sha256_hex(&pixels);
            assert_eq!(pixels.len(), w as usize * h as usize * 4);
            let corner = ((28 * w + 50) * 4) as usize;
            assert_eq!(&pixels[corner..corner + 4], &[255; 4]);
            measurements.push_str(&format!("{name} {w} {h} {ns} {hash}\n"));
            if std::env::var_os("SGT_SELECTION_SAVE_FRAMES").is_some() {
                for p in pixels.as_chunks_mut::<4>().0 {
                    p.swap(0, 2);
                }
                image::save_buffer(
                    root.join(format!("selection-{name}.png")),
                    &pixels,
                    w as u32,
                    h as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
        let after = gui_resources_snapshot().gdi_objects;
        assert!(
            after <= start + 2,
            "GDI objects grew from {start} to {after}"
        );
        assert!(!unsafe { IsWindowVisible(window.0).as_bool() });
        std::fs::write(root.join("selection-times.txt"), measurements).unwrap();
    })
    .unwrap();
}

#[test]
#[ignore = "isolated synthetic bitmap crop timing"]
fn measure_frozen_bitmap_crop() {
    use windows::Win32::Foundation::RECT;
    let root = crate::paths::runtime_state_root().expect("isolated profile");
    let (x, y, _, _) = shell_policy::virtual_screen_rect();
    let capture = bitmap((x, y), 3840, 2160);
    let mut measurements = String::new();
    let start = gui_resources_snapshot().gdi_objects;
    for (name, w, h, repeats) in [
        ("tiny", 37, 21, 30),
        ("small", 680, 280, 10),
        ("large", 1953, 1037, 3),
        ("full", 3800, 2110, 2),
    ] {
        let rect = RECT {
            left: x + 17,
            top: y + 9,
            right: x + 17 + w,
            bottom: y + 9 + h,
        };
        let crop = || capture.crop(rect).unwrap();
        let expected = crate::crypto::sha256_hex(crop().as_raw());
        let start = Instant::now();
        for _ in 1..repeats {
            std::hint::black_box(crop());
        }
        let result = crop();
        let ns = start.elapsed().as_nanos() / repeats;
        assert_eq!(result.dimensions(), (w as u32, h as u32));
        assert_eq!(crate::crypto::sha256_hex(result.as_raw()), expected);
        measurements.push_str(&format!("{name} {w} {h} {ns} {expected}\n"));
    }
    let after = gui_resources_snapshot().gdi_objects;
    assert!(
        after <= start + 2,
        "GDI objects grew from {start} to {after}"
    );
    std::fs::write(root.join("crop-times.txt"), measurements).unwrap();
}
