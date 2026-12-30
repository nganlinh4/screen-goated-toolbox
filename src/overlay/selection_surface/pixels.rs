use crate::overlay::rounded_selection::RoundedSelection;
use windows::Win32::Foundation::RECT;

/// Darken BGR channels by a fixed-point factor in 0..=256 and restore opaque alpha.
pub(crate) fn dim_pixels(pixels: &mut [u32], factor: u32) {
    // In debug builds each intrinsic call costs more than the packed loop.
    dim_channels::<{ !cfg!(debug_assertions) }>(pixels, factor);
}

pub(super) fn dim_channels<const VECTORIZE: bool>(pixels: &mut [u32], factor: u32) {
    debug_assert!(factor <= 256);
    #[cfg(target_arch = "x86_64")]
    let pixels = if VECTORIZE {
        use std::arch::x86_64::*;
        let (blocks, tail) = pixels.as_chunks_mut::<4>();
        // SAFETY: SSE2 is part of the x64 baseline. Every unaligned load/store
        // stays in a complete four-pixel block. 255 * 256 fits in u16.
        unsafe {
            let zero = _mm_setzero_si128();
            let scale = _mm_set1_epi16(factor as i16);
            let alpha = _mm_set1_epi32(0xff00_0000_u32 as i32);
            for block in blocks {
                let value = _mm_loadu_si128(block.as_ptr().cast());
                let lo = _mm_unpacklo_epi8(value, zero);
                let hi = _mm_unpackhi_epi8(value, zero);
                let lo = _mm_srli_epi16(_mm_mullo_epi16(lo, scale), 8);
                let hi = _mm_srli_epi16(_mm_mullo_epi16(hi, scale), 8);
                let shaded = _mm_or_si128(_mm_packus_epi16(lo, hi), alpha);
                _mm_storeu_si128(block.as_mut_ptr().cast(), shaded);
            }
        }
        tail
    } else {
        pixels
    };
    for pixel in pixels {
        let rb = (((*pixel & 0x00ff_00ff) * factor) >> 8) & 0x00ff_00ff;
        let g = (((*pixel >> 8) & 0xff) * factor) & 0xff00;
        *pixel = 0xff00_0000 | rb | g;
    }
}

#[derive(Clone, Copy)]
pub(super) struct Shade {
    pub frozen: bool,
    pub alpha: u8,
}

impl Shade {
    fn outside(self, row: &mut [u32]) {
        if self.frozen {
            dim_pixels(row, 256 - u32::from(self.alpha));
        } else {
            row.fill(u32::from(self.alpha) << 24);
        }
    }

    fn edge(self, value: u32, (outer, border): (f32, f32)) -> u32 {
        let dim = (f32::from(self.alpha) / 255.0) * (1.0 - outer);
        if !self.frozen {
            let alpha = ((dim + border) * 255.0) as u32;
            let channel = (border * 255.0) as u32;
            return (alpha << 24) | (channel * 0x0001_0101);
        }
        let blend = |channel: u32| {
            ((channel as f32 * (1.0 - dim) * (1.0 - border) + 255.0 * border) as u32).min(255)
        };
        0xff00_0000
            | (blend((value >> 16) & 0xff) << 16)
            | (blend((value >> 8) & 0xff) << 8)
            | blend(value & 0xff)
    }

    pub fn paint(self, pixels: &mut [u32], width: i32, selection: Option<RECT>, clip: RECT) {
        let span = |y| (y * width + clip.left) as usize..(y * width + clip.right) as usize;
        let Some(rect) = selection else {
            for y in clip.top..clip.bottom {
                self.outside(&mut pixels[span(y)]);
            }
            return;
        };

        let shape = RoundedSelection::new(rect.left, rect.top, rect.right, rect.bottom);
        let corners = shape.corner_rows();
        let middle = rect.top + corners..rect.bottom - corners;
        let border_x = (rect.left - 10).clamp(clip.left, clip.right)
            ..(rect.right + 10).clamp(clip.left, clip.right);
        for y in clip.top..clip.bottom {
            let row = &mut pixels[span(y)];
            if y < rect.top - 10 || y >= rect.bottom + 10 {
                self.outside(row);
            } else if middle.contains(&y) {
                let left = rect.left.clamp(clip.left, clip.right);
                let right = rect.right.clamp(clip.left, clip.right);
                let (before, rest) = row.split_at_mut((left - clip.left) as usize);
                let (inner, after) = rest.split_at_mut((right - left) as usize);
                self.outside(before);
                self.outside(after);
                if self.frozen {
                    for pixel in inner.iter_mut() {
                        *pixel |= 0xff00_0000;
                    }
                } else {
                    inner.fill(0);
                }
                for offset in 0..2 {
                    for x in [rect.left + offset, rect.right - 1 - offset] {
                        if (left..right).contains(&x) {
                            inner[(x - left) as usize] = 0xffff_ffff;
                        }
                    }
                }
            } else {
                self.outside(&mut row[..(border_x.start - clip.left) as usize]);
                for x in border_x.clone() {
                    let pixel = &mut row[(x - clip.left) as usize];
                    *pixel = self.edge(*pixel, shape.coverage(x, y));
                }
                self.outside(&mut row[(border_x.end - clip.left) as usize..]);
            }
        }
    }
}
