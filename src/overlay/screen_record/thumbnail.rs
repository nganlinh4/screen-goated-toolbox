use base64::Engine as _;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

/// Let a window paint itself, without what lies over it. The outer `size` of
/// the window is scaled to `target`; returns top-down BGRA pixels, or
/// nothing when the window does not answer.
pub(crate) fn print_window(hwnd: HWND, size: (i32, i32), target: (i32, i32)) -> Option<Vec<u8>> {
    if !super::window_responsiveness::window_answers_messages(hwnd) {
        return None;
    }
    unsafe {
        let screen = crate::win_gdi::WindowDc::get(None)?;
        let source_dc = crate::win_gdi::MemoryDc::create_compatible(Some(screen.raw()))?;
        let source_raw = CreateCompatibleBitmap(screen.raw(), size.0, size.1);
        let source_bitmap = crate::win_gdi::OwnedGdiObject::from_raw(source_raw.into())?;
        let selected_source =
            crate::win_gdi::SelectedObject::select(source_dc.raw(), source_bitmap.raw())?;
        if !PrintWindow(hwnd, source_dc.raw(), PRINT_WINDOW_FLAGS(2)).as_bool() {
            return None;
        }

        let target_dc = crate::win_gdi::MemoryDc::create_compatible(Some(screen.raw()))?;
        let target_raw = CreateCompatibleBitmap(screen.raw(), target.0, target.1);
        let target_bitmap = crate::win_gdi::OwnedGdiObject::from_raw(target_raw.into())?;
        let selected_target =
            crate::win_gdi::SelectedObject::select(target_dc.raw(), target_bitmap.raw())?;
        let _ = SetStretchBltMode(target_dc.raw(), HALFTONE);
        let _ = StretchBlt(
            target_dc.raw(),
            0,
            0,
            target.0,
            target.1,
            Some(source_dc.raw()),
            0,
            0,
            size.0,
            size.1,
            SRCCOPY,
        );

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: target.0,
                biHeight: -target.1,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        drop(selected_target);
        let mut pixels = vec![0_u8; (target.0 * target.1 * 4) as usize];
        let lines = GetDIBits(
            target_dc.raw(),
            target_raw,
            0,
            target.1 as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        drop((
            target_bitmap,
            target_dc,
            selected_source,
            source_bitmap,
            source_dc,
            screen,
        ));
        (lines != 0).then_some(pixels)
    }
}

pub(crate) fn capture_window_thumbnail(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut rect = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(hwnd, &mut rect).is_err()
        {
            return None;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return None;
        }
        let scale = (250.0 / width.max(height) as f32).min(1.0);
        let target_width = ((width as f32 * scale).round() as i32).max(1);
        let target_height = ((height as f32 * scale).round() as i32).max(1);

        let mut pixels = print_window(hwnd, (width, height), (target_width, target_height))?;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        let image = image::RgbaImage::from_raw(target_width as u32, target_height as u32, pixels)?;
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 75)
            .encode_image(&image::DynamicImage::ImageRgba8(image))
            .ok()?;
        Some(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(jpeg)
        ))
    }
}
