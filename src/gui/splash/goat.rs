//! The resident goat: a rim-lit ibex on a crag that watches the sky while the splash
//! waits, then springs for the water on dismissal. It lives inside the scene, so the
//! parting veil takes it in mid-leap.

use super::canvas::{DrawCtx, HY, add_light, bayer, hash2, mix_rgb, smooth};
use super::palette::{Palette, WHITE};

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
const CROUCH_SPAN: f32 = 0.05;
const LEAP_SPAN: f32 = 0.52;
const LEAP_REACH: f32 = 62.0;
const LEAP_RISE: f32 = 13.0;
/// How far below the ledge the leap ends, in the water.
const LEAP_DROP: f32 = 34.0;

/// Horizontal centre of the goat, kept clear of the wordmark on every aspect ratio.
fn perch_x(w: usize) -> i32 {
    let cx = w as f32 * 0.5;
    (cx + (cx * 0.62).clamp(66.0, 142.0)).round() as i32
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
                32..58 => PERCH_H + 6 - (dx - 32) / 2 + ledge,
                58..70 => 7 - (dx - 58) / 2 + ledge.min(0),
                _ => 0,
            };
            h.max(0) as usize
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
        let beside = if x as i32 > gx {
            x + 1
        } else {
            x.saturating_sub(1)
        };
        let beside = crag.get(beside).copied().unwrap_or(0);
        let lit = smooth(64.0, 8.0, (x as i32 - gx).abs() as f32);
        for y in top..HY {
            let idx = y * w + x;
            let cliff = (x as i32) < gx && y < HY - beside;
            dc.light[idx] = 0;
            dc.body[idx] = 1.0;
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

/// Draws the goat into the scene, before the lake so that the water mirrors it.
pub(super) fn draw_goat(dc: &mut DrawCtx<'_>, t: f32, exit_elapsed: Option<f32>) {
    match exit_elapsed {
        Some(e) if e >= CROUCH_SPAN => draw_leaping(dc, e),
        _ => draw_standing(dc, t, i32::from(exit_elapsed.is_some())),
    }
}

fn plot(dc: &mut DrawCtx<'_>, (x, y): (i32, i32), (col, glow): (u32, f32)) {
    if (0..dc.w as i32).contains(&x) && (0..HY as i32).contains(&y) {
        let idx = y as usize * dc.w + x as usize;
        dc.color[idx] = col;
        dc.light[idx] = 0;
        dc.body[idx] = 1.0;
        add_light(dc.light, idx, dc.pal.ridge_rim, glow);
    }
}

fn draw_standing(dc: &mut DrawCtx<'_>, t: f32, crouch: i32) {
    let x0 = perch_x(dc.w) - STAND_W / 2;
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
            let look = if part == b'o' && blink {
                (dc.pal.ridge_near, 0.0)
            } else {
                shade(STAND, x, y, dc.pal)
            };
            plot(dc, (x0 + x + dx, y0 + y + dy + crouch), look);
        }
    }
}

/// Goat centre and feet height at leap progress `u`.
fn leap_at(w: usize, u: f32) -> (f32, f32) {
    let feet = (HY as i32 - PERCH_H) as f32;
    (
        perch_x(w) as f32 - LEAP_REACH * u,
        feet - LEAP_RISE * 4.0 * u * (1.0 - u) + LEAP_DROP * u * u,
    )
}

/// Bounding box `(x0, x1, y0, y1)` outside which [`airspace`] is guaranteed to be `0.0`.
pub(super) fn airspace_bounds(w: usize) -> (usize, usize, usize, usize) {
    let (goat_x, feet) = leap_at(w, 0.28);
    let cy = feet - LEAP.len() as f32 * 0.5;
    let rx = 1.7 * 34.0;
    let ry = 1.7 * 24.0;
    (
        (goat_x - rx).floor().max(0.0) as usize,
        ((goat_x + rx).ceil() as usize).min(w.saturating_sub(1)),
        (cy - ry).floor().max(0.0) as usize,
        ((cy + ry).ceil() as usize).min(super::canvas::H.saturating_sub(1)),
    )
}

/// 1 where the goat flies before the wind takes it, falling to 0 around that.
pub(super) fn airspace(w: usize, x: f32, y: f32) -> f32 {
    let (goat_x, feet) = leap_at(w, 0.28);
    let dx = (x - goat_x) * (1.0 / 34.0);
    let dy = (y - feet + LEAP.len() as f32 * 0.5) * (1.0 / 24.0);
    smooth(1.7, 0.75, (dx * dx + dy * dy).sqrt())
}

/// The lake is drawn afterwards and swallows whatever dips below the waterline.
fn draw_leaping(dc: &mut DrawCtx<'_>, exit_elapsed: f32) {
    for (at, (x, y)) in leaping_cells(dc.w, exit_elapsed) {
        let look = shade(LEAP, x, y, dc.pal);
        plot(dc, at, look);
    }
}

/// Every cell of the goat in mid-air: where it is on the canvas and in the sprite.
pub(super) fn leaping_cells(
    w: usize,
    exit_elapsed: f32,
) -> impl Iterator<Item = ((i32, i32), (i32, i32))> {
    let u = (exit_elapsed - CROUCH_SPAN) / LEAP_SPAN;
    let (x, feet) = leap_at(w, u);
    let (width, height) = (LEAP[0].len() as i32, LEAP.len() as i32);
    let half_w = width / 2;
    let x0 = x.round() as i32 - half_w;
    let y0 = feet.round() as i32 - height;
    // Nose up at take-off, down towards the water.
    let tilt = 0.24 - 0.72 * u;
    (0..height)
        .flat_map(move |y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| cell(LEAP, x, y) != b'.')
        .map(move |(x, y)| {
            let lift = ((x - half_w) as f32 * tilt).round() as i32;
            ((x0 + x, y0 + y + lift), (x, y))
        })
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
