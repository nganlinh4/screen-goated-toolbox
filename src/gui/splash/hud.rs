//! Splash interface layer: product title, version divider, prompt, and mood toggle.

use super::canvas::{
    DrawCtx, SKY_LIFT, T_VEIL_DELAY, add_light, blend_px, mix_rgb, out_quart, over, smooth,
};
use super::palette::{Palette, WHITE, hex};
use super::pixel::{self, Face, TextStyle};
use eframe::egui::Color32;

const CHIP_SIZE: i32 = 13;

const TITLE: &str = "SCREEN GOATED TOOLBOX";
const VERSION: &str = concat!("V", env!("CARGO_PKG_VERSION"));
/// Canvas rows of the text block; the version sits inside the divider line.
const TITLE_Y: i32 = 142 + SKY_LIFT as i32;
const VERSION_Y: i32 = TITLE_Y + 11;
const DIVIDER_Y: usize = 155 + SKY_LIFT;
const PROMPT_Y: i32 = TITLE_Y + 23;
const CHIP_Y: i32 = PROMPT_Y + 14;
/// Half the divider width in cells, matching the title above it.
const DIVIDER_HALF: i32 = 62;

const MOON_7X7: [&[u8; 7]; 7] = [
    b"0011100", b"0111000", b"1110000", b"1110000", b"1110001", b"0111110", b"0011100",
];

pub(super) struct Hud {
    pub prompt: &'static str,
    pub chip_hovered: bool,
    pub t: f32,
    pub exit_elapsed: Option<f32>,
}

/// Draws the text and the mood toggle over the finished picture.
pub(super) fn draw(pixels: &mut [Color32], w: usize, pal: &Palette, hud: &Hud) {
    let leave = leave_alpha(hud.exit_elapsed);
    if leave <= 0.01 {
        return;
    }
    let t = hud.t;
    let mut line = |text: &str, face: Face, top: i32, reveal_half: f32, ink: u32, alpha: f32| {
        let style = TextStyle {
            face,
            top,
            reveal_half,
            ink,
            shadow: pal.word_outline,
            alpha: alpha * leave,
        };
        pixel::draw_line(pixels, w, text, &style);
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
        hud.prompt,
        Face::Small,
        PROMPT_Y,
        f32::INFINITY,
        mix_rgb(pal.sub_dim, pal.sub_ink, 0.35),
        smooth(0.84, 1.10, t) * pulse,
    );
    draw_mood_chip(
        pixels,
        w,
        pal,
        smooth(0.74, 1.10, t) * leave,
        hud.chip_hovered,
    );
}

/// Whether a cell belongs to the mood toggle, with a forgiving margin.
pub(super) fn chip_contains(w: usize, x: i32, y: i32) -> bool {
    const MARGIN: i32 = 2;
    let (left, reach) = (chip_left(w) - MARGIN, CHIP_SIZE + 2 * MARGIN);
    (left..left + reach).contains(&x) && (CHIP_Y - MARGIN..CHIP_Y - MARGIN + reach).contains(&y)
}

fn chip_left(w: usize) -> i32 {
    w as i32 / 2 - CHIP_SIZE / 2
}

fn draw_mood_chip(pixels: &mut [Color32], w: usize, pal: &Palette, alpha: f32, hovered: bool) {
    if alpha <= 0.01 {
        return;
    }
    let x0 = chip_left(w);
    let mut cell = |x: i32, y: i32, col: u32, a: f32| {
        let idx = (CHIP_Y + y) as usize * w + (x0 + x) as usize;
        pixels[idx] = over(pixels[idx], col, a * alpha);
    };
    let fill = if pal.is_night {
        hex(0x091322)
    } else {
        hex(0x112945)
    };
    let border = mix_rgb(pal.accent, WHITE, 0.42);
    let (border_k, fill_k) = if hovered { (0.95, 0.78) } else { (0.48, 0.44) };
    let on_edge = |v: i32| v == 0 || v == CHIP_SIZE - 1;
    for y in 0..CHIP_SIZE {
        for x in 0..CHIP_SIZE {
            match (on_edge(x), on_edge(y)) {
                (true, true) => {}
                (false, false) => cell(x, y, fill, fill_k),
                _ => cell(x, y, border, border_k),
            }
        }
    }
    if pal.is_night {
        for dy in -1..=1 {
            for dx in -1..=1 {
                cell(6 + dx, 6 + dy, WHITE, 0.92);
            }
        }
        for (dx, dy) in [(0, 3), (3, 0), (2, 2), (2, -2)] {
            cell(6 + dx, 6 + dy, pal.accent, 0.85);
            cell(6 - dx, 6 - dy, pal.accent, 0.85);
        }
    } else {
        for (y, row) in (3..).zip(MOON_7X7) {
            for (x, &ch) in (3..).zip(row) {
                if ch == b'1' {
                    cell(x, y, WHITE, 0.94);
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
pub(super) fn draw_divider(dc: &mut DrawCtx<'_>, t: f32, exit_elapsed: Option<f32>) {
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
