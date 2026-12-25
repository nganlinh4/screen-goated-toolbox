//! The scene's ragged edge, where it thins out into the desktop around it.
//!
//! There is no frame: every cell knows how far out it lies, roughened by cloud-like
//! noise in the sky and by horizontal streaks on the water, and its cover falls away in
//! a few steps. During the intro the same field is opened by a front that spreads from
//! the wordmark.

use super::canvas::{CY, H, HY, SharedTables, T_ALIGN, bayer, lerp, out_quad, out_quart, smooth};
use super::palette::Palette;
use std::f32::consts::TAU;

/// Radii in cells of the first glimpse around the disc, up to the ignition.
const GLIMPSE: (f32, f32) = (25.0, 34.0);
/// Up to here the scene is whole; beyond it, it breaks up. Air thins out over a longer
/// way than water.
const SOLID_NIGHT_AIR: f32 = 0.62;
const SOLID_DAY_AIR: f32 = 0.55;
const SOLID_WATER: f32 = 0.74;
const SWAY_STEPS: usize = 64;
/// Steps from nothing to a whole scene.
const SHELVES: f32 = 6.0;

pub(super) struct Outline {
    w: usize,
    /// Roughened lens distance from the middle of the horizon, for the closing edge.
    billow: Vec<f32>,
    /// How whole the scene is: 0 where nothing is left of it, 1 and above in its middle.
    whole: Vec<f32>,
    /// How far out clouds and hills may stand on their own.
    outreach: Vec<f32>,
    /// Roughened distance from the wordmark in cells.
    spread: Vec<f32>,
    /// How strongly light may spill past the edge; 0 at the border of the stage.
    spill: Vec<f32>,
    sway: Vec<u8>,
    farthest: f32,
}

/// A lens resting on the horizon: its sides run out to points along the waterline.
fn lens_distance(dx: f32, y: f32, w: usize) -> f32 {
    let horizon = HY as f32;
    let nx = dx.abs() / (w as f32 * 0.5);
    let ny = if y < horizon {
        (horizon - y) / horizon
    } else {
        (y - horizon) / (H as f32 - horizon)
    };
    (nx.powf(2.5) + ny.powf(1.45)).powf(0.56)
}

impl Outline {
    pub(super) fn new(w: usize, pal: &Palette, tables: &SharedTables) -> Self {
        let solid_air = if pal.is_night {
            SOLID_NIGHT_AIR
        } else {
            SOLID_DAY_AIR
        };
        let seed = pal.seed;
        let n = w * H;
        let (mut whole, mut spread) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let (mut outreach, mut billow) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let (mut spill, mut sway) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let cx = w as f32 * 0.5;
        let (off_x, off_y) = ((seed as f32 * 23.7) % 128.0, (seed as f32 * 41.3) % 128.0);
        let mut farthest = 0.0_f32;
        for y in 0..H {
            let yf = y as f32;
            // The nearer the waterline, the flatter the shapes the scene breaks into.
            let wet = smooth(HY as f32 - 16.0, HY as f32 + 2.0, yf);
            for x in 0..w {
                let xf = x as f32;
                let (nx, ny) = (xf + off_x, yf + off_y);
                // Billows: folding the noise gives round lobes with sharp creases.
                let fold = |v: f32| (v * 2.0 - 1.0).abs();
                let lobe = fold(tables.veil_a.sample(nx * 0.42, ny * 0.60));
                let puff = fold(tables.veil_a.sample(nx * 1.05 + 40.0, ny * 1.45));
                let wisp = tables.veil_b.sample(nx * 0.90 + 31.0, ny * 1.40);
                let cloud = lobe * 1.30 + puff * 0.42 + (wisp - 0.5) * 0.30;
                let sliver = tables.veil_b.sample(nx * 0.075, ny * 1.70);
                let ripple = tables.veil_b.sample(nx * 0.24 + 57.0, ny * 3.10);
                let streak = (sliver - 0.30) * 2.10 + (ripple - 0.5) * 0.70;
                let rough = lerp(cloud, streak, wet).clamp(0.0, 1.3);
                let d = lens_distance(xf - cx, yf, w);
                billow.push(d + (rough - 0.65) * 0.30 + (bayer(x, y) - 0.5) * 0.03);
                let solid = lerp(solid_air, SOLID_WATER, wet);
                let edge = smooth(solid - 0.03, solid + 0.14, d);
                whole.push((1.0 - d - rough * 0.34 * edge) / (1.0 - solid) + 0.08);
                let from_word = (xf - cx).hypot((yf - CY) * 1.12);
                spread.push(from_word + (rough - 0.5) * (6.0 + from_word * 0.20));
                let border = xf.min(w as f32 - 1.0 - xf).min(yf).min((H - 1) as f32 - yf);
                let side = xf.min(w as f32 - 1.0 - xf);
                outreach.push(smooth(4.0, 64.0, side + (rough - 0.6) * 22.0));
                spill.push(smooth(0.0, 34.0, border) * smooth(1.35, 0.85, d));
                sway.push(((wisp * 2.6 + lobe).fract() * SWAY_STEPS as f32) as u8);
                farthest = farthest.max(from_word * 1.20 + 6.0);
            }
        }
        Self {
            w,
            billow,
            whole,
            outreach,
            spread,
            spill,
            sway,
            farthest,
        }
    }

    /// How far the scene's light has spread past its edge at `t`; it runs ahead of the
    /// opening front.
    pub(super) fn light_radius(&self, t: f32) -> f32 {
        if t < T_ALIGN {
            0.0
        } else {
            self.front(t) * 1.5
        }
    }

    pub(super) fn spill(&self, idx: usize, light_radius: f32) -> f32 {
        self.spill[idx] * smooth(0.0, 60.0, light_radius - self.spread[idx])
    }

    /// Writes how much of each cell the scene covers at `t`, and how bright the opening
    /// front burns there.
    pub(super) fn update(&self, t: f32, body: &[f32], cover: &mut [f32], rim: &mut [f32]) {
        let mut sway = [0.0_f32; SWAY_STEPS];
        for (i, slot) in sway.iter_mut().enumerate() {
            *slot = (t * 0.9 + i as f32 / SWAY_STEPS as f32 * TAU).sin() * 0.05;
        }
        let w = self.w;
        let front = self.front(t);
        let faint = smooth(0.0, 0.09, t);
        let opening = front < self.farthest;
        let front_width = lerp(3.0, 26.0, smooth(GLIMPSE.1, self.farthest, front));
        for (idx, (cover, rim)) in cover.iter_mut().zip(rim.iter_mut()).enumerate() {
            let whole = self.whole[idx];
            let mut c = 1.0;
            if whole < 1.1 {
                let grain = bayer(idx % w, idx / w);
                let swayed = whole + sway[self.sway[idx] as usize & (SWAY_STEPS - 1)];
                c = ((swayed * SHELVES + (grain - 0.5) * 0.5).floor() / SHELVES).clamp(0.0, 1.0);
                // Clouds and hills are whole or not there at all.
                if body
                    .get(idx)
                    .is_some_and(|&b| b * self.outreach[idx] > grain)
                {
                    c = 1.0;
                }
            }
            *rim = 0.0;
            if opening {
                let behind = front - self.spread[idx];
                if behind <= 0.0 {
                    c = 0.0;
                } else if behind < front_width {
                    *rim = (1.0 - behind / front_width) * c;
                }
                c *= faint;
            }
            *cover = c;
        }
    }

    /// Billows out until the scene hides the app window, just before it parts there.
    /// `amount` runs from 0 to 1.
    pub(super) fn close_over(&self, half: (f32, f32), amount: f32, cover: &mut [f32]) {
        let (cx, cy) = (self.w as f32 * 0.5, H as f32 * 0.5);
        let columns = |dx: f32| ((cx + dx).max(0.0) as usize).min(self.w - 1);
        let rows = |dy: f32| ((cy + dy).max(0.0) as usize).min(H - 1);
        let (left, right) = (columns(-half.0 - 1.0), columns(half.0 + 1.0));
        let (top, bottom) = (rows(-half.1 - 1.0), rows(half.1 + 1.0));
        let along = (left..=right).flat_map(|x| [top * self.w + x, bottom * self.w + x]);
        let down = (top..=bottom).flat_map(|y| [y * self.w + left, y * self.w + right]);
        let farthest = along
            .chain(down)
            .map(|i| self.billow[i])
            .fold(0.0, f32::max);
        let reach = lerp(SOLID_DAY_AIR, farthest, amount.clamp(0.0, 1.0));
        for (c, &billow) in cover.iter_mut().zip(&self.billow) {
            if billow <= reach {
                *c = 1.0;
            }
        }
    }

    fn front(&self, t: f32) -> f32 {
        if t < T_ALIGN {
            lerp(GLIMPSE.0, GLIMPSE.1, out_quad(t / T_ALIGN))
        } else {
            let u = (t - T_ALIGN) / 0.62;
            let eased = out_quart(u) * 0.35 + 0.65 * smooth(0.0, 1.0, u);
            lerp(GLIMPSE.1, self.farthest + 2.0, eased)
        }
    }
}
