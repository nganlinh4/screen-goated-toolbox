//! Fast in-memory red-crosshair visual calibration stamped directly onto the
//! post-action BGRA frame before WIC JPEG encoding (~50 us, zero decode cost).
//!
//! Only applied to the screenshot returned inside a `do` tool response so the
//! model immediately sees where its last pointer action actually landed and can
//! self-correct on the next step without occluding live screen captures or OCR.

const RING_RADIUS: i32 = 14;
const ARM_EXTEND: i32 = 7;
const DOT_RADIUS: i32 = 3;

/// BGRA colors (blue, green, red, alpha).
const RED: [u8; 4] = [32, 32, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// Draw a crisp red crosshair + white-haloed ring centered at `(cx, cy)` inside
/// a top-down `width x height` 32-bit BGRA buffer.
pub(super) fn draw_crosshair_bgra(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    cx: i32,
    cy: i32,
) {
    if width == 0 || height == 0 || pixels.len() < width * height * 4 {
        return;
    }
    let cx = cx.clamp(0, width as i32 - 1);
    let cy = cy.clamp(0, height as i32 - 1);

    let mut set_px = |x: i32, y: i32, color: [u8; 4]| {
        if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
            let offset = (y as usize * width + x as usize) * 4;
            pixels[offset..offset + 4].copy_from_slice(&color);
        }
    };

    // White outer halo ring + red inner ring (2px thick).
    let outer_min = (RING_RADIUS + 1).pow(2);
    let outer_max = (RING_RADIUS + 3).pow(2);
    let inner_min = (RING_RADIUS - 2).pow(2);
    let inner_max = (RING_RADIUS + 1).pow(2);
    let dot_max = DOT_RADIUS.pow(2);
    let span = RING_RADIUS + 3;
    for dy in -span..=span {
        for dx in -span..=span {
            let dist2 = dx * dx + dy * dy;
            if (outer_min..=outer_max).contains(&dist2) {
                set_px(cx + dx, cy + dy, WHITE);
            } else if (inner_min..=inner_max).contains(&dist2) || dist2 <= dot_max {
                set_px(cx + dx, cy + dy, RED);
            }
        }
    }

    // Crisp crosshair arms (white halo behind 2px red lines).
    let arm = RING_RADIUS + ARM_EXTEND;
    for d in -arm..=arm {
        for w in [-1, 2] {
            set_px(cx + d, cy + w, WHITE);
            set_px(cx + w, cy + d, WHITE);
        }
    }
    for d in -arm..=arm {
        for w in 0..=1 {
            set_px(cx + d, cy + w, RED);
            set_px(cx + w, cy + d, RED);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crosshair_stamps_red_center_and_ring_without_touching_corners() {
        let (w, h) = (120_usize, 80_usize);
        let mut pixels = vec![40_u8; w * h * 4];
        draw_crosshair_bgra(&mut pixels, w, h, 60, 40);
        let px = |x: usize, y: usize| -> [u8; 4] {
            let off = (y * w + x) * 4;
            pixels[off..off + 4].try_into().unwrap()
        };
        assert_eq!(px(60, 40), RED);
        assert_eq!(px(60 + RING_RADIUS as usize, 40), RED);
        // Diagonal (11, 11): dist^2 = 242 lies inside the white outer halo ring (225..=289).
        assert_eq!(px(60 + 11, 40 + 11), WHITE);
        assert_eq!(px(0, 0), [40, 40, 40, 40]);
        assert_eq!(px(w - 1, h - 1), [40, 40, 40, 40]);
    }

    #[test]
    fn crosshair_clamps_safely_at_image_edges() {
        let (w, h) = (64_usize, 64_usize);
        let mut pixels = vec![0_u8; w * h * 4];
        draw_crosshair_bgra(&mut pixels, w, h, -10, 999);
        assert_eq!(&pixels[(63 * w) * 4..(63 * w) * 4 + 4], &RED);
    }
}
