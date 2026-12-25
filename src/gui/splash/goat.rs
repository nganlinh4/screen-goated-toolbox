//! The resident goat: a rim-lit ibex on a crag that watches the sky while the splash
//! waits, then leaps over the wordmark as the veil parts.

use super::canvas::{DrawCtx, H, HY, T_VEIL_DELAY, add_light, bayer, hash2, mix_rgb, smooth};
use super::palette::{Palette, WHITE};
use super::sparks::plot_pixel;
use eframe::egui::Color32;

/// Sprite cells: `B` body, `F` belly shade, `S` far legs, `K` hooves, `H`/`h` horn and
/// its ridges, `E` ear, `D` beard, `T` tail, `o` eye. The rim light is derived from the
/// silhouette, so one drawing serves every palette.
type Sprite = [&'static str];

const STAND: &Sprite = &[
    ".......HHHHH...........",
    ".....HHHHhHHHH.........",
    "....HHh.....HHH........",
    "....HH........HH.......",
    "...HHH.........HH......",
    "...BBBB.EE......H......",
    "..BBBBBBEEE............",
    ".BoBBBBBB..............",
    "BBBBBBBBBB.............",
    "BBBBBBBBBBB..........T.",
    ".B.DBBBBBBBBB.......TT.",
    "...D.BBBBBBBBBBBBBBBTT.",
    "...DD.BBBBBBBBBBBBBBB..",
    "...D..BBBBBBBBBBBBBBBB.",
    "......BBBBBBBBBBBBBBBB.",
    "......BBBBBBBBBBBBBBBB.",
    ".......BBBBBBBBBBBBBBB.",
    ".......BBBBFFFFFFBBBBB.",
    ".......BBSSF....FSSBBB.",
    ".......BB.SS.....SSBBB.",
    ".......BB.SS....SS..BB.",
    ".......BB.SS....SS..BB.",
    ".......BB.SS.....SS.BB.",
    "......KKK.KK.....KK.KKK",
];

const LEAP: &Sprite = &[
    ".........HHHHH...............",
    ".......HHHHhHHHH.............",
    "......HHh.....HHH............",
    ".....HHH........HH...........",
    ".....BBBB.EE.....H...........",
    "....BBBBBBEEE.............T..",
    "...BoBBBBBB..............TT..",
    "..BBBBBBBBBBB...........TT...",
    "..BBBBBBBBBBBBBBBBBBBBBBTT...",
    "...B.DBBBBBBBBBBBBBBBBBBB....",
    ".....DDBBBBBBBBBBBBBBBBBBB...",
    ".....DBBBBBBBBBBBBBBBBBBBBB..",
    "...BBBBBBBBBBBBBBBBBBBBBBBB..",
    ".BBBB.BBBBBBBBBFFFFFBBBBBBBB.",
    "BBB..SSBBBFFF......SSS..BBBB.",
    "KK...SSS............SSS...BB.",
    ".......SS.............SS...BB",
    "........KK.............SS..BB",
    "........................KK.KK",
];

const STAND_W: i32 = 23;
/// Rock height above the waterline at the goat's feet.
const PERCH_H: i32 = 16;
const LEAP_SPAN: f32 = 0.50;
const LEAP_REACH: f32 = 150.0;
const LEAP_RISE: f32 = 62.0;

/// Horizontal centre of the goat, kept clear of the wordmark on every aspect ratio.
fn perch_x(w: usize) -> i32 {
    let cx = w as f32 * 0.5;
    (cx + (cx * 0.69).clamp(60.0, 150.0)).round() as i32
}

fn cell(sprite: &Sprite, x: i32, y: i32) -> u8 {
    if x < 0 || y < 0 {
        return b'.';
    }
    sprite
        .get(y as usize)
        .and_then(|row| row.as_bytes().get(x as usize))
        .copied()
        .unwrap_or(b'.')
}

/// Colour and glow of one sprite cell, lit from the sky above the wordmark (up-left).
fn shade(sprite: &Sprite, x: i32, y: i32, pal: &Palette) -> (u32, f32) {
    let part = cell(sprite, x, y);
    let coat = pal.ridge_near;
    // Horns stay dark by day, where a bright rim would dissolve into the sky.
    let (rim_k, horn_k) = if pal.is_night {
        (1.0, 0.42)
    } else {
        (0.62, 0.12)
    };
    let base = match part {
        b'o' => return (WHITE, 0.30),
        b'S' => mix_rgb(coat, pal.word_outline, 0.45),
        b'K' => mix_rgb(coat, pal.word_outline, 0.60),
        b'F' => mix_rgb(coat, pal.word_outline, 0.35),
        b'h' => mix_rgb(coat, pal.word_outline, 0.25),
        b'H' => mix_rgb(coat, pal.ridge_rim, horn_k),
        b'D' => mix_rgb(coat, pal.ridge_rim, horn_k * 0.9),
        _ => coat,
    };
    let edge = if cell(sprite, x, y - 1) == b'.' {
        0.85
    } else if cell(sprite, x - 1, y) == b'.' {
        0.60
    } else {
        0.0
    };
    let catches = match part {
        b'B' | b'E' | b'T' => 1.0,
        b'H' | b'D' if pal.is_night => 1.0,
        b'H' | b'D' => 0.55,
        b'S' => 0.20,
        _ => 0.0,
    };
    let rim = edge * catches * rim_k;
    let glow = if pal.is_night { rim * 0.26 } else { 0.0 };
    (mix_rgb(base, pal.ridge_rim, rim), glow)
}

/// Per-column rock height above the waterline.
pub(super) fn build_crag(w: usize, seed: u32) -> Vec<usize> {
    let gx = perch_x(w);
    (0..w as i32)
        .map(|x| {
            let dx = x - gx;
            let ledge = (hash2(x.div_euclid(3), 11, seed) * 3.0) as i32 - 1;
            let h = match dx {
                ..-21 => 0,
                -21..-19 => 2,
                -19..-17 => 6,
                -17..-15 => 11,
                -15..-13 => 14,
                -13..13 => PERCH_H,
                13..17 => PERCH_H + 2 + ledge,
                17..32 => PERCH_H + 6 + ledge,
                _ => (PERCH_H + 6 - (dx - 32) / 4).max(5) + ledge,
            };
            h as usize
        })
        .collect()
}

pub(super) fn draw_crag(dc: &mut DrawCtx<'_>, crag: &[usize]) {
    let (w, pal) = (dc.w, dc.pal);
    let face_col = mix_rgb(pal.ridge_near, pal.ridge_far, 0.55);
    let gx = perch_x(w);
    for (x, &height) in crag.iter().enumerate() {
        if height == 0 {
            continue;
        }
        let top = HY - height;
        let left_open = x == 0 || crag[x - 1] < height;
        let lit = smooth(64.0, 8.0, (x as i32 - gx).abs() as f32);
        for y in top..HY {
            let idx = y * w + x;
            let cliff = left_open && y < HY - crag[x.saturating_sub(1)];
            dc.light[idx] = 0;
            dc.color[idx] = if y == top || cliff {
                let k = if y == top { 0.72 } else { 0.38 } * lit;
                add_light(dc.light, idx, pal.ridge_rim, k * 0.30);
                mix_rgb(pal.ridge_near, pal.ridge_rim, k)
            } else if (1.0 - (y - top) as f32 / 9.0) * 0.62 * lit > bayer(x, y) {
                face_col
            } else {
                pal.ridge_near
            };
        }
    }
}

/// Draws the standing goat into the scene (before the lake, so the water mirrors it).
/// Returns immediately once the leap has begun.
pub(super) fn draw_standing(dc: &mut DrawCtx<'_>, t: f32, exit_elapsed: Option<f32>) {
    if exit_elapsed.is_some_and(|e| e >= T_VEIL_DELAY) {
        return;
    }
    let (w, pal) = (dc.w, dc.pal);
    let crouch = i32::from(exit_elapsed.is_some());
    let x0 = perch_x(w) - STAND_W / 2;
    let y0 = HY as i32 - PERCH_H - STAND.len() as i32;
    // Small, unsynchronised habits keep a still animal alive.
    let ear_up = (t + 0.9).rem_euclid(3.7) < 0.16 || (t + 0.6).rem_euclid(3.7) < 0.10;
    let blink = (t + 1.7).rem_euclid(4.3) < 0.12;
    let wagging = (t + 2.2).rem_euclid(5.1) < 0.9;
    let wag = i32::from(wagging && (t * 9.0).sin() > 0.0);
    let breeze = i32::from((t * 1.3).sin() > 0.35);
    for (y, row) in STAND.iter().enumerate() {
        let y = y as i32;
        for x in 0..row.len() as i32 {
            let part = cell(STAND, x, y);
            if part == b'.' {
                continue;
            }
            let (dx, dy) = match part {
                b'E' if ear_up => (0, -1),
                b'T' if y < 11 => (wag, 0),
                b'D' if y > 10 => (breeze, 0),
                // Bending the legs lowers the body onto unmoved hooves.
                b'K' => (0, -crouch),
                _ => (0, 0),
            };
            let (mut col, mut glow) = shade(STAND, x, y, pal);
            if part == b'o' && blink {
                (col, glow) = (pal.ridge_near, 0.0);
            }
            let (px, py) = (x0 + x + dx, y0 + y + dy + crouch);
            if (0..w as i32).contains(&px) && (0..HY as i32).contains(&py) {
                let idx = py as usize * w + px as usize;
                dc.color[idx] = col;
                dc.light[idx] = 0;
                add_light(dc.light, idx, pal.ridge_rim, glow);
            }
        }
    }
}

/// Goat centre and feet height at leap progress `u`.
fn leap_at(w: usize, u: f32) -> (f32, f32) {
    let feet = (HY as i32 - PERCH_H) as f32;
    let x = perch_x(w) as f32 - LEAP_REACH * u;
    (x, feet - LEAP_RISE * 4.0 * u * (1.0 - u))
}

/// Draws the leap over the composited frame, so the goat clears the parting veil and
/// crosses the live interface before scattering into light.
pub(super) fn draw_leap(
    pixels: &mut [Color32],
    w: usize,
    pal: &Palette,
    exit_elapsed: Option<f32>,
) {
    let Some(e) = exit_elapsed.filter(|&e| e >= T_VEIL_DELAY) else {
        return;
    };
    let u = (e - T_VEIL_DELAY) / LEAP_SPAN;
    if u >= 1.0 {
        return;
    }
    let is_day = !pal.is_night;
    let vanish = smooth(0.66, 0.96, u);
    let sprite_h = LEAP.len() as f32;
    for k in 1..=22 {
        let past = u - k as f32 * 0.016;
        if past <= 0.0 {
            break;
        }
        let (x, feet) = leap_at(w, past);
        let scatter = |salt: i32, reach: f32| (hash2(k, salt, pal.seed) - 0.5) * reach;
        let at = (
            (x + 10.0 + scatter(1, 12.0)).round() as i32,
            (feet - sprite_h * 0.45 + scatter(2, 13.0) + k as f32 * 0.25).round() as i32,
        );
        let fade = (1.0 - k as f32 / 23.0) * (1.0 - vanish * 0.6);
        let col = if is_day {
            pal.veil_edge
        } else if k % 2 == 0 {
            pal.spark_core
        } else {
            pal.spark_tail
        };
        plot_pixel(pixels, w, is_day, at, col, fade, 0.8);
        if k % 3 == 1 {
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let arm = (at.0 + dx, at.1 + dy);
                plot_pixel(pixels, w, is_day, arm, col, fade * 0.55, 0.6);
            }
        }
    }

    let (x, feet) = leap_at(w, u);
    let half_w = LEAP[0].len() as i32 / 2;
    let x0 = x.round() as i32 - half_w;
    // Nose up while rising, down while falling.
    let tilt = (1.0 - 2.0 * u) * 0.26;
    let y0 = (feet - sprite_h).round() as i32;
    for (y, row) in LEAP.iter().enumerate() {
        for x in 0..row.len() as i32 {
            if cell(LEAP, x, y as i32) == b'.' {
                continue;
            }
            let lift = ((x - half_w) as f32 * tilt).round() as i32;
            let (px, py) = (x0 + x, y0 + y as i32 + lift);
            if !(0..w as i32).contains(&px) || !(0..H as i32).contains(&py) {
                continue;
            }
            let (pxu, pyu) = (px as usize, py as usize);
            if bayer(pxu, pyu) < vanish {
                continue;
            }
            let (col, _) = shade(LEAP, x, y as i32, pal);
            let col = mix_rgb(col, pal.spark_core, vanish * 0.8);
            pixels[pyu * w + pxu] = Color32::from_rgb(
                (col & 0xFF) as u8,
                ((col >> 8) & 0xFF) as u8,
                ((col >> 16) & 0xFF) as u8,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::canvas::{MAX_W, MIN_W};
    use super::*;

    #[test]
    fn sprites_are_rectangular_and_use_only_known_cells() {
        for sprite in [STAND, LEAP] {
            for row in sprite {
                assert_eq!(row.len(), sprite[0].len(), "{row}");
                assert!(row.bytes().all(|b| b".BFSKHhEDTo".contains(&b)), "{row}");
            }
        }
        assert_eq!(STAND[0].len() as i32, STAND_W);
    }

    #[test]
    fn the_goat_stands_on_level_rock_clear_of_the_wordmark_at_every_width() {
        for w in MIN_W..=MAX_W {
            let (x0, crag) = (perch_x(w) - STAND_W / 2, build_crag(w, 101));
            let wordmark_right = w as i32 / 2 + 38;
            assert!(x0 > wordmark_right, "{w}: goat at {x0} meets the wordmark");
            assert!(x0 + STAND_W <= w as i32, "{w}: goat leaves the canvas");
            for x in x0 + 6..x0 + STAND_W {
                assert_eq!(crag[x as usize], PERCH_H as usize, "{w}: hooves at {x}");
            }
        }
    }
}
