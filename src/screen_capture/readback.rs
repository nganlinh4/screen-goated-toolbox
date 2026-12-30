//! Capture input is in physical desktop coordinates. Convert to local pixels
//! only when reading a frozen bitmap, using its original desktop origin.

use super::{GdiCapture, gdi_error};
use crate::overlay::cached_dib::CachedDib;
use crate::win_gdi::{MemoryDc, SelectedObject, WindowDc};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{BitBlt, CLR_INVALID, GdiFlush, GetPixel, HDC, SRCCOPY};

/// A frozen source can be read in strips. A live source must use a single
/// transfer so that moving content cannot change between strips.
const STRIP_PIXELS: i32 = (128 * 1024) / 4;

pub(super) fn intersection(rect: RECT, bounds: RECT) -> Option<RECT> {
    let visible = RECT {
        left: rect.left.max(bounds.left),
        top: rect.top.max(bounds.top),
        right: rect.right.min(bounds.right),
        bottom: rect.bottom.min(bounds.bottom),
    };
    (visible.left < visible.right && visible.top < visible.bottom).then_some(visible)
}

pub(crate) fn visible_region(rect: RECT) -> Option<RECT> {
    intersection(rect, super::desktop_bounds())
}

/// Capture exactly the requested area, without saving the rest of the desktop.
pub(crate) fn capture_region(rect: RECT) -> Result<RgbaImage> {
    ensure!(
        visible_region(rect) == Some(rect),
        "capture outside desktop"
    );
    let screen = WindowDc::get(None).ok_or_else(|| gdi_error("screen DC"))?;
    read_rgba(screen.raw(), rect, rect.bottom - rect.top)
}

impl GdiCapture {
    fn local_point(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        let x = x.checked_sub(self.origin.0)?;
        let y = y.checked_sub(self.origin.1)?;
        ((0..self.width).contains(&x) && (0..self.height).contains(&y)).then_some((x, y))
    }

    fn with_bitmap<T>(&self, read: impl FnOnce(HDC) -> Result<T>) -> Result<T> {
        let dc = MemoryDc::create_compatible(None).ok_or_else(|| gdi_error("capture DC"))?;
        // SAFETY: The capture owns this bitmap for the entire read. The
        // selection guard restores the DC before it is destroyed.
        let _selected = unsafe { SelectedObject::select(dc.raw(), self.hbitmap.into()) }
            .ok_or_else(|| gdi_error("select capture"))?;
        read(dc.raw())
    }

    pub(crate) fn color_at(&self, point: POINT) -> Result<String> {
        let (x, y) = self
            .local_point(point.x, point.y)
            .context("point outside capture")?;
        self.with_bitmap(|dc| {
            // SAFETY: dc holds the selected capture and the point is in bounds.
            let color = unsafe { GetPixel(dc, x, y) }.0;
            ensure!(color != CLR_INVALID, "could not read color");
            let [r, g, b, _] = color.to_le_bytes();
            Ok(format!("#{r:02X}{g:02X}{b:02X}"))
        })
    }

    pub(crate) fn crop(&self, rect: RECT) -> Result<RgbaImage> {
        let (left, top) = self
            .local_point(rect.left, rect.top)
            .context("crop outside capture")?;
        let (Some(right), Some(bottom)) = (
            rect.right.checked_sub(self.origin.0),
            rect.bottom.checked_sub(self.origin.1),
        ) else {
            anyhow::bail!("invalid crop bounds")
        };
        ensure!(
            left < right && right <= self.width && top < bottom && bottom <= self.height,
            "invalid crop bounds"
        );
        let rows = (STRIP_PIXELS / (right - left)).max(1).min(bottom - top);
        let local = RECT {
            left,
            top,
            right,
            bottom,
        };
        self.with_bitmap(|dc| read_rgba(dc, local, rows))
    }
}

fn read_rgba(source: HDC, area: RECT, rows: i32) -> Result<RgbaImage> {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    let stride = width as usize * 4;
    let mut dib = CachedDib::empty();
    dib.ensure(width, rows)
        .ok_or_else(|| gdi_error("crop surface"))?;
    let dest = MemoryDc::create_compatible(Some(source)).ok_or_else(|| gdi_error("crop DC"))?;
    // SAFETY: The bitmap and both DCs are alive throughout the transfer.
    // Pixel access starts after GDI completes and ends before the next copy.
    unsafe {
        let _selected = SelectedObject::select(dest.raw(), dib.bitmap().into())
            .ok_or_else(|| gdi_error("select crop surface"))?;
        let mut image = RgbaImage::new(width as u32, height as u32);
        for (index, out) in image
            .as_mut()
            .chunks_mut(stride * rows as usize)
            .enumerate()
        {
            let y = area.top + index as i32 * rows;
            let count = (out.len() / stride) as i32;
            BitBlt(
                dest.raw(),
                0,
                0,
                width,
                count,
                Some(source),
                area.left,
                y,
                SRCCOPY,
            )?;
            ensure!(GdiFlush().as_bool(), "screen copy did not finish");
            // Top-down, 32 bits per pixel with no row padding. The final
            // strip may cover just a prefix of the staging bitmap.
            let src = std::slice::from_raw_parts(dib.bits().cast::<u32>(), out.len() / 4);
            rgba::<{ !cfg!(debug_assertions) }>(src, out.as_chunks_mut::<4>().0);
        }
        Ok(image)
    }
}

fn rgba<const VECTORIZE: bool>(src: &[u32], dest: &mut [[u8; 4]]) {
    debug_assert_eq!(src.len(), dest.len());
    #[cfg(target_arch = "x86_64")]
    let (src, dest) = if VECTORIZE {
        use std::arch::x86_64::*;
        let (blocks, tail) = src.as_chunks::<4>();
        let (out, rest) = dest.as_chunks_mut::<4>();
        // SAFETY: Each block covers exactly 16 bytes, may be unaligned,
        // and does not alias the output. SSE2 is mandatory on x86-64.
        unsafe {
            let rb = _mm_set1_epi32(0x00ff_00ff);
            let green = _mm_set1_epi32(0x0000_ff00);
            let alpha = _mm_set1_epi32(0xff00_0000u32 as i32);
            for (pixels, output) in blocks.iter().zip(out) {
                let value = _mm_loadu_si128(pixels.as_ptr().cast());
                let swapped = _mm_or_si128(_mm_srli_epi32(value, 16), _mm_slli_epi32(value, 16));
                let rgb = _mm_or_si128(_mm_and_si128(swapped, rb), _mm_and_si128(value, green));
                _mm_storeu_si128(output.as_mut_ptr().cast(), _mm_or_si128(alpha, rgb));
            }
        }
        (tail, rest)
    } else {
        (src, dest)
    };
    for (pixel, out) in src.iter().zip(dest) {
        *out = ((pixel.swap_bytes() >> 8) | 0xff00_0000).to_le_bytes();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn single_transfer_and_strips_match_across_partial_last_rows() {
        let capture = super::super::tests::bitmap();
        let area = super::RECT {
            left: 1,
            top: 0,
            right: 6,
            bottom: 7,
        };
        capture
            .with_bitmap(|dc| {
                let expected = super::read_rgba(dc, area, 7)?;
                assert_eq!(expected.get_pixel(1, 3).0, [0x12, 0x34, 0x56, 255]);
                for rows in 1..7 {
                    assert_eq!(super::read_rgba(dc, area, rows)?, expected);
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn every_lane_and_odd_tail_swaps_red_and_blue_and_replaces_alpha() {
        let src: Vec<u32> = (0..521u32).map(|k| k.wrapping_mul(0xa847_2df7)).collect();
        for n in 1..=517 {
            let mut actual = vec![[0; 4]; n + 2];
            let mut scalar = actual.clone();
            super::rgba::<true>(&src[1..=n], &mut actual[1..=n]);
            super::rgba::<false>(&src[1..=n], &mut scalar[1..=n]);
            assert_eq!(actual, scalar);
            assert_eq!(actual[0], [0; 4]);
            assert_eq!(actual[n + 1], [0; 4]);
            for i in 1..=n {
                let [b, g, r, _] = src[i].to_le_bytes();
                assert_eq!(actual[i], [r, g, b, 255]);
            }
        }
    }
}
