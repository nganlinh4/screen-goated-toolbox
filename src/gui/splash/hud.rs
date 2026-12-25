//! Splash interface layer: mood-toggle chip, product title, version divider, and prompt.

use super::canvas::{DrawCtx, T_VEIL_DELAY, add_light, blend_px, mix_rgb, out_quart, smooth};
use super::palette::{Palette, WHITE, hex};
use super::pixel::{self, Face, TextStyle};
use eframe::egui::{self, Color32, Pos2};

pub(super) const CHIP_X0: usize = 7;
pub(super) const CHIP_Y0: usize = 7;
pub(super) const CHIP_SIZE: usize = 13;

const TITLE: &str = "SCREEN GOATED TOOLBOX";
const VERSION: &str = concat!("V", env!("CARGO_PKG_VERSION"));
/// Canvas rows of the text block; the version sits inside the divider line.
const TITLE_Y: f32 = 142.0;
const VERSION_Y: f32 = 153.0;
const DIVIDER_Y: usize = 155;
const PROMPT_Y: f32 = 165.0;
/// Half the divider width in cells, matching the title above it.
const DIVIDER_HALF: i32 = 62;

const MOON_7X7: [&[u8; 7]; 7] = [
    b"0011100", b"0111000", b"1110000", b"1110000", b"1110001", b"0111110", b"0011100",
];

pub(super) fn draw_theme_chip(
    color: &mut [u32],
    w: usize,
    pal: &Palette,
    alpha: f32,
    hovered: bool,
) {
    if alpha <= 0.01 {
        return;
    }
    let fill = if pal.is_night {
        hex(0x091322)
    } else {
        hex(0x112945)
    };
    let border = mix_rgb(pal.accent, WHITE, 0.42);
    let (border_k, fill_k) = if hovered { (0.95, 0.78) } else { (0.48, 0.44) };
    for y in 0..CHIP_SIZE {
        for x in 0..CHIP_SIZE {
            let edge_x = x == 0 || x + 1 == CHIP_SIZE;
            let edge_y = y == 0 || y + 1 == CHIP_SIZE;
            if edge_x && edge_y {
                continue;
            }
            let edge = edge_x || edge_y;
            blend_px(
                color,
                (CHIP_Y0 + y) * w + (CHIP_X0 + x),
                if edge { border } else { fill },
                alpha * if edge { border_k } else { fill_k },
            );
        }
    }
    let icx = (CHIP_X0 + 6) as i32;
    let icy = (CHIP_Y0 + 6) as i32;
    if pal.is_night {
        for dy in -1..=1 {
            for dx in -1..=1 {
                blend_px(
                    color,
                    (icy + dy) as usize * w + (icx + dx) as usize,
                    WHITE,
                    alpha * 0.92,
                );
            }
        }
        for (dx, dy) in [
            (0, -3),
            (0, 3),
            (-3, 0),
            (3, 0),
            (-2, -2),
            (2, -2),
            (-2, 2),
            (2, 2),
        ] {
            blend_px(
                color,
                (icy + dy) as usize * w + (icx + dx) as usize,
                pal.accent,
                alpha * 0.85,
            );
        }
    } else {
        for (gy, row) in MOON_7X7.iter().enumerate() {
            for (gx, &ch) in row.iter().enumerate() {
                if ch == b'1' {
                    blend_px(
                        color,
                        (CHIP_Y0 + 3 + gy) * w + (CHIP_X0 + 3 + gx),
                        WHITE,
                        alpha * 0.94,
                    );
                }
            }
        }
    }
}

/// Half-width in cells that the divider and the title have unrolled to, from the centre.
fn unrolled_half(t: f32) -> f32 {
    DIVIDER_HALF as f32 * out_quart((t - 0.48) / 0.66)
}

fn leave_alpha(exit_elapsed: Option<f32>) -> f32 {
    exit_elapsed.map_or(1.0, |e| 1.0 - smooth(0.0, T_VEIL_DELAY + 0.05, e))
}

/// Hairline on both sides of the version, unrolling outward with hot tips.
pub(super) fn draw_version_divider(dc: &mut DrawCtx<'_>, t: f32, exit_elapsed: Option<f32>) {
    let a = smooth(0.52, 0.80, t) * leave_alpha(exit_elapsed);
    if a <= 0.01 {
        return;
    }
    let (w, pal) = (dc.w, dc.pal);
    let cxi = dc.cx.round() as i32;
    let gap = pixel::width_cells(VERSION, Face::Small) as i32 / 2 + 5;
    let half = unrolled_half(t).round() as i32;
    let settle_glow = 1.0 - smooth(1.06, 1.38, t);
    for dist in gap..=half {
        let fade = smooth(
            DIVIDER_HALF as f32 + 2.0,
            (DIVIDER_HALF - 22) as f32,
            dist as f32,
        );
        let tip = smooth((half - 6) as f32, half as f32, dist as f32) * settle_glow;
        let col = if tip > 0.45 { WHITE } else { pal.accent };
        let line_a = a * (0.50 + 0.40 * settle_glow) * fade;
        for x in [cxi - dist, cxi + dist] {
            if (0..w as i32).contains(&x) {
                let idx = DIVIDER_Y * w + x as usize;
                blend_px(dc.color, idx, col, (line_a + tip * a * 0.5).min(1.0));
                add_light(dc.light, idx, col, line_a * 0.40 + tip * a * 0.80);
            }
        }
    }
}

/// Paints the title, version, and prompt above the uploaded canvas.
pub(super) fn paint_text(
    painter: &egui::Painter,
    pal: &Palette,
    prompt: &str,
    canvas: (Pos2, f32),
    t: f32,
    exit_elapsed: Option<f32>,
) {
    let leave = leave_alpha(exit_elapsed);
    if leave <= 0.01 {
        return;
    }
    let (center_top, cell) = canvas;
    let line = |text: &str, face: Face, row: f32, reveal_half: f32, ink: u32, alpha: f32| {
        pixel::draw_line(
            painter,
            text,
            TextStyle {
                face,
                center_x: center_top.x,
                top_y: center_top.y + row * cell,
                cell_size: cell,
                reveal_half,
                color: with_alpha(ink, alpha * leave),
                shadow: with_alpha(pal.word_outline, alpha * leave * 0.85),
            },
        );
    };
    let half = unrolled_half(t);
    line(TITLE, Face::Large, TITLE_Y, half, pal.sub_ink, 1.0);
    line(
        VERSION,
        Face::Small,
        VERSION_Y,
        f32::INFINITY,
        pal.accent,
        smooth(0.62, 0.90, t),
    );
    let pulse = 0.86 + 0.14 * ((t - 1.10) * 3.1).cos();
    line(
        prompt,
        Face::Small,
        PROMPT_Y,
        f32::INFINITY,
        mix_rgb(pal.sub_dim, pal.sub_ink, 0.35),
        smooth(0.84, 1.10, t) * pulse,
    );
}

fn with_alpha(packed: u32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (packed & 0xFF) as u8,
        ((packed >> 8) & 0xFF) as u8,
        ((packed >> 16) & 0xFF) as u8,
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::super::canvas::MIN_W;
    use super::*;

    #[test]
    fn the_title_unrolls_completely_and_fits_the_narrowest_canvas() {
        let title = pixel::width_cells(TITLE, Face::Large);
        let unrolled = 2 * unrolled_half(10.0).round() as usize;
        assert!(title > 0 && title <= unrolled && unrolled < MIN_W);
        assert!(pixel::width_cells(VERSION, Face::Small) > 0);
    }
}
