//! Shared pixel-buffer constants, color math, tiled fractal noise, and baked tables
//! for the Syzygy Horizon splash renderer.
//!
//! Separate opaque-color and additive-light compositing and the tiled value-noise
//! field follow `pixelfx` (MIT; see module note in `mod.rs`), whose noise layout was
//! originally adapted from Sprite Fusion's pixel-art VFX suite (MIT, 2026 Hugo Duprez).

pub(super) use super::noise::{NoiseField, PowLut, SinLut, hash2, to_fx};
use super::palette::Palette;
use super::wordmark::{Glyph, build_glyphs};
use eframe::egui::Color32;
use std::sync::OnceLock;

pub(super) struct DrawCtx<'a> {
    pub w: usize,
    pub cx: f32,
    pub color: &'a mut [u32],
    pub light: &'a mut [u32],
    /// How solid each sky cell is: clouds, hills, and the goat outreach the scene's edge.
    pub body: &'a mut [f32],
    pub sky_ang: &'a [f32],
    pub sky_dist: &'a [f32],
    pub pal: &'a Palette,
    pub tables: &'a SharedTables,
}

#[derive(Clone, Copy)]
pub(super) struct HeroPhase {
    pub t: f32,
    pub align_u: f32,
    pub unfurl: f32,
    pub flash: f32,
}

#[derive(Clone, Copy)]
pub(super) struct StarStyle {
    pub arm: f32,
    pub col: u32,
    pub core_col: u32,
    pub alpha: f32,
    pub light_k: f32,
}

pub(super) const BASE_W: usize = 250;
pub(super) const MIN_W: usize = 240;
pub(super) const MAX_W: usize = 864;
pub(super) const H: usize = 256;
/// Rows of open sky above the composition, which was drawn for a wordmark at row 60.
pub(super) const SKY_LIFT: usize = 38;
pub(super) const CY: f32 = 60.0 + SKY_LIFT as f32;
pub(super) const HY: usize = 113 + SKY_LIFT;
pub(super) const WATER_H: usize = H - HY;
/// Radius shared by the eclipse and the day sun, so both seat the `G`.
pub(super) const R_DISC: f32 = 20.0;
pub(super) const BEAD_BASE: f32 = -0.58;

pub(super) const T_ALIGN: f32 = 0.30;
pub(super) const T_VEIL_SPAN: f32 = 0.75;

pub(super) const BAYER4: [f32; 16] = [
    0.5 / 16.0,
    8.5 / 16.0,
    2.5 / 16.0,
    10.5 / 16.0,
    12.5 / 16.0,
    4.5 / 16.0,
    14.5 / 16.0,
    6.5 / 16.0,
    3.5 / 16.0,
    11.5 / 16.0,
    1.5 / 16.0,
    9.5 / 16.0,
    15.5 / 16.0,
    7.5 / 16.0,
    13.5 / 16.0,
    5.5 / 16.0,
];

#[inline(always)]
pub(super) fn bayer(x: usize, y: usize) -> f32 {
    BAYER4[((y & 3) << 2) | (x & 3)]
}

#[inline(always)]
pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline(always)]
pub(super) fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let denom = e1 - e0;
    if denom.abs() < 1e-6 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
pub(super) fn out_quad(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u
}

#[inline(always)]
pub(super) fn out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline(always)]
pub(super) fn in_cubic(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    u * u * u
}

#[inline(always)]
pub(super) fn in_out_cubic(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    if u < 0.5 {
        4.0 * u * u * u
    } else {
        1.0 - (-2.0 * u + 2.0).powi(3) * 0.5
    }
}

#[inline(always)]
pub(super) fn out_quart(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    let u2 = u * u;
    1.0 - u2 * u2
}

#[inline(always)]
pub(super) fn out_quint(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    let u2 = u * u;
    1.0 - u2 * u2 * u
}

#[inline]
pub(super) fn out_expo(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    if u >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * u)
    }
}

#[inline(always)]
pub(super) fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = (t.clamp(0.0, 1.0) * 256.0 + 0.5) as i32;
    let ar = (a & 0xFF) as i32;
    let ag = ((a >> 8) & 0xFF) as i32;
    let ab = ((a >> 16) & 0xFF) as i32;
    let r = ar + ((((b & 0xFF) as i32 - ar) * t) >> 8);
    let g = ag + (((((b >> 8) & 0xFF) as i32 - ag) * t) >> 8);
    let bl = ab + (((((b >> 16) & 0xFF) as i32 - ab) * t) >> 8);
    0xFF00_0000 | ((bl as u32) << 16) | ((g as u32) << 8) | r as u32
}

#[inline(always)]
pub(super) fn blend_px(buf: &mut [u32], idx: usize, col: u32, alpha: f32) {
    if alpha <= 0.003 {
        return;
    }
    if alpha >= 0.997 {
        buf[idx] = col;
        return;
    }
    let dst = buf[idx];
    if (dst >> 24) == 0 {
        let a = (alpha * 255.0).round() as u32;
        buf[idx] = (a << 24) | (col & 0x00FF_FFFF);
        return;
    }
    buf[idx] = mix_rgb(dst, col, alpha);
}

/// Lays `col` at opacity `a` over a premultiplied cell, transparent or not.
#[inline(always)]
pub(super) fn over(dst: Color32, col: u32, a: f32) -> Color32 {
    if a <= 0.004 {
        return dst;
    }
    let q = (a.min(1.0) * 256.0 + 0.5) as u32;
    let keep = 256 - q;
    let mix =
        |src: u32, d: u8| (((src & 0xFF) * q + u32::from(d) * keep + 128) >> 8).min(255) as u8;
    Color32::from_rgba_premultiplied(
        mix(col, dst.r()),
        mix(col >> 8, dst.g()),
        mix(col >> 16, dst.b()),
        mix(255, dst.a()),
    )
}

#[inline(always)]
pub(super) fn add_light(light: &mut [u32], idx: usize, col: u32, k: f32) {
    if k <= 0.002 {
        return;
    }
    let q = (k * 256.0 + 0.5) as u32;
    let dst = light[idx];
    let r = (dst & 0xFF) + (((col & 0xFF) * q + 128) >> 8);
    let g = ((dst >> 8) & 0xFF) + ((((col >> 8) & 0xFF) * q + 128) >> 8);
    let b = ((dst >> 16) & 0xFF) + ((((col >> 16) & 0xFF) * q + 128) >> 8);
    light[idx] = ((if b > 255 { 255 } else { b }) << 16)
        | ((if g > 255 { 255 } else { g }) << 8)
        | if r > 255 { 255 } else { r };
}

pub(super) fn add_glow_ellipse(
    light: &mut [u32],
    width: usize,
    (cx, cy): (f32, f32),
    (rx, ry): (f32, f32),
    col: u32,
    strength: f32,
) {
    if strength <= 0.004 || rx < 0.8 || ry < 0.8 {
        return;
    }
    let y0 = (cy - ry).floor().max(0.0) as usize;
    let y1 = (cy + ry).ceil().min((HY - 1) as f32) as usize;
    let inv_x = 1.0 / rx;
    let inv_y = 1.0 / ry;
    let cr = col & 0xFF;
    let cg = (col >> 8) & 0xFF;
    let cb = (col >> 16) & 0xFF;
    let max_x = (width - 1) as f32;
    for y in y0..=y1 {
        let dy = (y as f32 - cy) * inv_y;
        let dy2 = dy * dy;
        if dy2 >= 1.0 {
            continue;
        }
        let span = (1.0 - dy2).sqrt() * rx;
        let rx0 = (cx - span).floor().max(0.0) as usize;
        let rx1 = (cx + span).ceil().min(max_x) as usize;
        let row = y * width;
        for x in rx0..=rx1 {
            let dx = (x as f32 - cx) * inv_x;
            let d2 = dx * dx + dy2;
            if d2 >= 1.0 {
                continue;
            }
            let one_m = 1.0 - d2;
            let q = (one_m * one_m * strength * 256.0) as u32;
            let idx = row + x;
            let dst = light[idx];
            let r = (dst & 0xFF) + ((cr * q) >> 8);
            let g = ((dst >> 8) & 0xFF) + ((cg * q) >> 8);
            let b = ((dst >> 16) & 0xFF) + ((cb * q) >> 8);
            light[idx] = ((if b > 255 { 255 } else { b }) << 16)
                | ((if g > 255 { 255 } else { g }) << 8)
                | if r > 255 { 255 } else { r };
        }
    }
}

#[inline]
pub(super) fn add_glow_disc(
    light: &mut [u32],
    width: usize,
    cx: f32,
    cy: f32,
    rad: f32,
    col: u32,
    k: f32,
) {
    add_glow_ellipse(light, width, (cx, cy), (rad, rad), col, k);
}

#[inline(always)]
pub(super) fn sample_ramp(ramp: &[u32], u: f32, dither: f32) -> u32 {
    let t = (u + dither).clamp(0.0, 0.9999) * ramp.len() as f32;
    ramp[(t as usize).min(ramp.len() - 1)]
}

#[inline(always)]
pub(super) fn blend_ramp(ramp: &[u32], u: f32) -> u32 {
    let x = u.clamp(0.0, 1.0) * (ramp.len() - 1) as f32;
    let i = (x as usize).min(ramp.len() - 2);
    mix_rgb(ramp[i], ramp[i + 1], x - i as f32)
}

pub(super) fn draw_star4(
    color: &mut [u32],
    light: &mut [u32],
    width: usize,
    x: f32,
    y: f32,
    style: StarStyle,
) {
    let StarStyle {
        arm,
        col,
        core_col,
        alpha,
        light_k,
    } = style;
    if alpha <= 0.02 || arm < 0.7 {
        return;
    }
    let xi = x.round() as i32;
    let yi = y.round() as i32;
    let n = arm.ceil() as i32;
    let wi = width as i32;
    for i in -n..=n {
        let u = (i.abs() as f32) / (arm + 0.01);
        if u >= 1.0 {
            continue;
        }
        let a = (1.0 - u) * (1.0 - u) * alpha;
        let c = if u < 0.36 { core_col } else { col };
        let px = xi + i;
        if (0..wi).contains(&px) && (0..HY as i32).contains(&yi) {
            let idx = yi as usize * width + px as usize;
            blend_px(color, idx, c, a);
            add_light(light, idx, c, a * light_k);
        }
        let py = yi + i;
        if i != 0 && (0..wi).contains(&xi) && (0..HY as i32).contains(&py) {
            let idx = py as usize * width + xi as usize;
            blend_px(color, idx, c, a);
            add_light(light, idx, c, a * light_k);
        }
    }
}

/// Deterministic Xorshift32 PRNG matching lightweight procedural seeding.
pub(super) struct Rng(u32);

impl Rng {
    pub(super) fn new(seed: u32) -> Self {
        Self(seed.max(1) ^ 0x6D2B_79F5)
    }

    pub(super) fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    pub(super) fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    pub(super) fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }

    pub(super) fn int_inclusive(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.next_u32() as usize) % (hi - lo + 1)
    }
}

pub(super) fn build_sky_polar(width: usize, cx: f32) -> (Vec<f32>, Vec<f32>) {
    let sky_n = width * HY;
    let mut sky_ang = vec![0.0_f32; sky_n];
    let mut sky_dist = vec![0.0_f32; sky_n];
    for y in 0..HY {
        let dy = y as f32 - CY;
        let row = y * width;
        for x in 0..width {
            let dx = x as f32 - cx;
            sky_ang[row + x] = dy.atan2(dx);
            sky_dist[row + x] = (dx * dx + dy * dy).sqrt();
        }
    }
    (sky_ang, sky_dist)
}

pub(super) struct SharedTables {
    pub aur_prof: [f32; 201],
    pub sin: SinLut,
    pub pow056: PowLut<512>,
    pub pow040: PowLut<512>,
    pub pow094: PowLut<256>,
    pub aurora_noise: NoiseField,
    pub swell: NoiseField,
    pub body: NoiseField,
    pub mist: NoiseField,
    pub veil_a: NoiseField,
    pub veil_b: NoiseField,
    pub glyphs: [Glyph; 3],
}

pub(super) fn shared() -> &'static SharedTables {
    static TABLES: OnceLock<SharedTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut aur_prof = [0.0_f32; 201];
        for (i, slot) in aur_prof.iter_mut().enumerate() {
            let v = i as f32 / 200.0;
            *slot = if v < 0.038 {
                2.65
            } else if v < 0.23 {
                1.18 - v
            } else {
                (1.0 - v).powf(1.48) * 0.94
            };
        }
        SharedTables {
            aur_prof,
            sin: SinLut::new(),
            pow056: PowLut::new(0.56, 0.04, 2.5),
            pow040: PowLut::new(0.40, 1.0, 6.0),
            pow094: PowLut::new(0.94, 0.04, 2.5),
            aurora_noise: NoiseField::bake(506, 256, 128, &[8, 16, 32]),
            swell: NoiseField::bake(7, 128, 64, &[8, 16, 32]),
            body: NoiseField::bake(5, 128, 64, &[4, 8, 16]),
            mist: NoiseField::bake(9, 128, 64, &[4, 8]),
            veil_a: NoiseField::bake(31, 128, 128, &[4, 8, 16]),
            veil_b: NoiseField::bake(67, 128, 128, &[8, 16, 32]),
            glyphs: build_glyphs(),
        }
    })
}

/// Separable O(1)-per-pixel running-sum box blur over rows `y_min..=y_max` of a grid.
#[allow(clippy::too_many_arguments)]
pub(super) fn box_blur_grid(
    width: usize,
    height: usize,
    src: &[f32],
    tmp: &mut [f32],
    dst: &mut [f32],
    r: i32,
    y_min: usize,
    y_max: usize,
) {
    if y_min > y_max || y_min >= height {
        dst.fill(0.0);
        return;
    }
    let ru = r as usize;
    let inv = 1.0 / (2 * ru + 1) as f32;
    let max_x = width - 1;
    let y0 = y_min.min(height - 1);
    let y1 = y_max.min(height - 1);
    let out0 = y0.saturating_sub(ru);
    let out1 = (y1 + ru).min(height - 1);
    dst[..out0 * width].fill(0.0);
    if out1 + 1 < height {
        dst[(out1 + 1) * width..].fill(0.0);
    }

    for y in y0..=y1 {
        let o = y * width;
        let sr = &src[o..o + width];
        let tr = &mut tmp[o..o + width];
        let mut acc = sr[0] * (ru + 1) as f32;
        for k in 1..=ru {
            acc += sr[k.min(max_x)];
        }
        let mid_end = width.saturating_sub(ru + 1);
        let left_end = ru.min(width);
        for x in 0..left_end {
            tr[x] = acc * inv;
            acc += sr[(x + ru + 1).min(max_x)] - sr[0];
        }
        if mid_end > left_end {
            for x in left_end..mid_end {
                tr[x] = acc * inv;
                acc += sr[x + ru + 1] - sr[x - ru];
            }
        }
        let right_start = left_end.max(mid_end);
        for (x, slot) in tr.iter_mut().enumerate().take(width).skip(right_start) {
            *slot = acc * inv;
            let sx = x.saturating_sub(ru);
            acc += sr[max_x] - sr[sx];
        }
    }

    let mut col_acc = [0.0_f32; MAX_W];
    let acc = &mut col_acc[..width];
    for k in out0 as i32 - r..=out0 as i32 + r {
        let ky = k.clamp(0, (height - 1) as i32) as usize;
        if ky >= y0 && ky <= y1 {
            let tr = &tmp[ky * width..(ky + 1) * width];
            for x in 0..width {
                acc[x] += tr[x];
            }
        }
    }
    let y0i = y0 as i32;
    let y1i = y1 as i32;
    let max_yi = (height - 1) as i32;
    for y in out0..=out1 {
        let dr = &mut dst[y * width..(y + 1) * width];
        for x in 0..width {
            dr[x] = acc[x] * inv;
        }
        let yi = y as i32;
        let ay = (yi + r + 1).min(max_yi);
        let sy = (yi - r).max(0);
        let add_in = ay >= y0i && ay <= y1i;
        let sub_in = sy >= y0i && sy <= y1i;
        if add_in && sub_in {
            let ar = &tmp[ay as usize * width..(ay as usize + 1) * width];
            let sbr = &tmp[sy as usize * width..(sy as usize + 1) * width];
            for x in 0..width {
                acc[x] += ar[x] - sbr[x];
            }
        } else if add_in {
            let ar = &tmp[ay as usize * width..(ay as usize + 1) * width];
            for x in 0..width {
                acc[x] += ar[x];
            }
        } else if sub_in {
            let sbr = &tmp[sy as usize * width..(sy as usize + 1) * width];
            for x in 0..width {
                acc[x] -= sbr[x];
            }
        }
    }
}
