//! The scene's ragged edge, where it thins out into the desktop around it.
//!
//! There is no frame: every cell knows how far out it lies, roughened by cloud-like
//! noise in the sky and by horizontal streaks on the water, and its cover falls away in
//! a few steps. During the intro the same field is opened by a front that spreads from
//! the wordmark.

use super::canvas::{
    BAYER4, CY, H, HY, MAX_W, SharedTables, T_ALIGN, lerp, out_quad, out_quart, smooth, to_fx,
};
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

/// Padding added around `window_half` so the settled scene cleanly hides the app window
/// (including its rounded corners) without snapping outward on dismissal.
const WINDOW_PAD: f32 = 2.0;
const DOME_POWER: f32 = 2.5;
/// Soft border margin kept transparent around the dome while settled.
const DOME_BORDER_X: f32 = 14.0;
const DOME_BORDER_Y: f32 = 10.0;
const DOME_FADE_MARGIN: f32 = 10.0;
/// Solid threshold guarantee for window-covering cells (clears sway and dither).
const SOLID_TARGET: f32 = 1.12;
const SOLID_CUTOFF: f32 = 1.1;

#[derive(Clone, Copy)]
struct EdgeCell {
    idx: u32,
    whole: f32,
    outreach: f32,
    grain: f32,
    sway: u8,
}

pub(super) struct Outline {
    w: usize,
    /// How whole the scene is: 0 where nothing is left of it, 1 and above in its middle.
    whole: Vec<f32>,
    /// Compact non-solid cells split by horizon so settled frames skip solid interiors
    /// and water cells skip `body`/`outreach` checks.
    sky_edge: Vec<EdgeCell>,
    water_edge: Vec<EdgeCell>,
    /// Localized feathered boost applied only for windows larger than the settled dome.
    close_boost: Vec<f32>,
    close_span: f32,
    /// How far out clouds and hills may stand on their own.
    outreach: Vec<f32>,
    /// Roughened distance from the wordmark in cells.
    spread: Vec<f32>,
    /// How strongly light may spill past the edge; 0 at the border of the stage.
    spill: Vec<f32>,
    sway: Vec<u8>,
    farthest: f32,
}

impl Outline {
    pub(super) fn new(
        w: usize,
        window_half: (f32, f32),
        pal: &Palette,
        tables: &SharedTables,
    ) -> Self {
        let solid_air = if pal.is_night {
            SOLID_NIGHT_AIR
        } else {
            SOLID_DAY_AIR
        };
        let seed = pal.seed;
        let n = w * H;
        let mut whole = vec![0.0_f32; n];
        let mut spread = vec![0.0_f32; n];
        let mut outreach = vec![0.0_f32; n];
        let mut spill = vec![0.0_f32; n];
        let mut sway = vec![0_u8; n];
        let (mut sky_edge, mut water_edge) = (Vec::new(), Vec::new());
        let cx = w as f32 * 0.5;
        let cy = H as f32 * 0.5;
        let hw = window_half.0 + WINDOW_PAD;
        let hh = window_half.1 + WINDOW_PAD;
        let ry_cap = (cy - DOME_BORDER_Y).max(1.0);
        let rx_cap = (cx - DOME_BORDER_X).max(1.0);
        let ry = ry_cap.min(hh / 0.62_f32.powf(1.0 / DOME_POWER));
        let y_term = (hh / ry.max(1.0)).powf(DOME_POWER);
        let rx = if y_term < 0.94 {
            rx_cap.min(hw / (1.0 - y_term).powf(1.0 / DOME_POWER))
        } else {
            rx_cap
        };
        let (off_x, off_y) = ((seed as f32 * 23.7) % 128.0, (seed as f32 * 41.3) % 128.0);
        let step_lobe = (0.42_f32 * 65536.0).round() as u32;
        let step_puff = (1.05_f32 * 65536.0).round() as u32;
        let step_wisp = (0.90_f32 * 65536.0).round() as u32;
        let step_sliver = (0.075_f32 * 65536.0).round() as u32;
        let step_ripple = (0.24_f32 * 65536.0).round() as u32;
        let u0_lobe = to_fx(off_x * 0.42);
        let u0_puff = to_fx(off_x * 1.05 + 40.0);
        let u0_wisp = to_fx(off_x * 0.90 + 31.0);
        let u0_sliver = to_fx(off_x * 0.075);
        let u0_ripple = to_fx(off_x * 0.24 + 57.0);
        let mut nx_pow = [0.0_f32; MAX_W];
        let mut dome_x_pow = [0.0_f32; MAX_W];
        let inv_hw = 1.0 / (w as f32 * 0.5);
        let inv_rx = 1.0 / rx;
        for x in 0..w {
            let adx = (x as f32 - cx).abs();
            nx_pow[x] = (adx * inv_hw).powf(2.5);
            dome_x_pow[x] = (adx * inv_rx).powf(DOME_POWER);
        }
        let horizon = HY as f32;
        let inv_horizon = 1.0 / horizon;
        let inv_water = 1.0 / (H as f32 - horizon);
        let inv_ry = 1.0 / ry;
        let inv_solid_air = 1.0 / (1.0 - solid_air);
        let mut farthest = 0.0_f32;
        for y in 0..H {
            let yf = y as f32;
            let ny = yf + off_y;
            let by = (y & 3) << 2;
            // The nearer the waterline, the flatter the shapes the scene breaks into.
            let wet = smooth(HY as f32 - 16.0, HY as f32 + 2.0, yf);
            let ny_pow = if yf < horizon {
                ((horizon - yf) * inv_horizon).powf(1.45)
            } else {
                ((yf - horizon) * inv_water).powf(1.45)
            };
            let row_lobe = tables.veil_a.row(ny * 0.60);
            let row_puff = tables.veil_a.row(ny * 1.45);
            let row_wisp = tables.veil_b.row(ny * 1.40);
            let row_sliver = tables.veil_b.row(ny * 1.70);
            let row_ripple = tables.veil_b.row(ny * 3.10);
            let (mut ul, mut up, mut uw) = (u0_lobe, u0_puff, u0_wisp);
            let (mut us, mut ur) = (u0_sliver, u0_ripple);
            let row_off = y * w;
            let ry_term = ((yf - cy).abs() * inv_ry).powf(DOME_POWER);
            let y_border = yf.min((H - 1) as f32 - yf);
            let solid = lerp(solid_air, SOLID_WATER, wet);
            let inv_solid = if wet == 0.0 {
                inv_solid_air
            } else {
                1.0 / (1.0 - solid)
            };
            let ddy = (yf - CY) * 1.12;
            let ddy2 = ddy * ddy;
            let whole_row = &mut whole[row_off..row_off + w];
            let spread_row = &mut spread[row_off..row_off + w];
            let out_row = &mut outreach[row_off..row_off + w];
            let spill_row = &mut spill[row_off..row_off + w];
            let sway_row = &mut sway[row_off..row_off + w];
            for x in 0..w {
                let xf = x as f32;
                // Billows: folding the noise gives round lobes with sharp creases.
                let lobe = (row_lobe.sample_fx(ul) * 2.0 - 1.0).abs();
                let puff = (row_puff.sample_fx(up) * 2.0 - 1.0).abs();
                let wisp = row_wisp.sample_fx(uw);
                let cloud = lobe * 1.30 + puff * 0.42 + (wisp - 0.5) * 0.30;
                let sliver = row_sliver.sample_fx(us);
                let ripple = row_ripple.sample_fx(ur);
                let streak = (sliver - 0.30) * 2.10 + (ripple - 0.5) * 0.70;
                let rough = lerp(cloud, streak, wet).clamp(0.0, 1.3);
                let d = tables.pow056.sample(nx_pow[x] + ny_pow);
                let edge = smooth(solid - 0.03, solid + 0.14, d);
                let whole_lens = (1.0 - d - rough * 0.34 * edge) * inv_solid + 0.08;
                let border = xf.min(w as f32 - 1.0 - xf).min(y_border);
                let border_fade = smooth(0.0, DOME_FADE_MARGIN, border);
                let dome_sum = dome_x_pow[x] + ry_term;
                let whole_dome = if dome_sum <= 1.0 {
                    1.14 * border_fade
                } else {
                    let out = tables.pow040.sample(dome_sum) - 1.0;
                    let dome_edge = smooth(0.0, 0.12, out);
                    (1.14 - out * 4.5 + (0.65 - rough) * 0.65 * dome_edge) * border_fade
                };
                let whole_val = whole_lens.max(whole_dome);
                whole_row[x] = whole_val;
                let ddx = xf - cx;
                let from_word = (ddx * ddx + ddy2).sqrt();
                spread_row[x] = from_word + (rough - 0.5) * (6.0 + from_word * 0.20);
                let side = xf.min(w as f32 - 1.0 - xf);
                let out_val = smooth(4.0, 64.0, side + (rough - 0.6) * 22.0);
                out_row[x] = out_val;
                spill_row[x] = smooth(0.0, 34.0, border) * smooth(1.35, 0.85, d);
                let sw = ((wisp * 2.6 + lobe).fract() * SWAY_STEPS as f32) as u8;
                sway_row[x] = sw;
                if whole_val < SOLID_CUTOFF {
                    let cell = EdgeCell {
                        idx: (row_off + x) as u32,
                        whole: whole_val,
                        outreach: out_val,
                        grain: BAYER4[by | (x & 3)],
                        sway: sw,
                    };
                    if y < HY {
                        sky_edge.push(cell);
                    } else {
                        water_edge.push(cell);
                    }
                }
                farthest = farthest.max(from_word * 1.20 + 6.0);
                ul = ul.wrapping_add(step_lobe);
                up = up.wrapping_add(step_puff);
                uw = uw.wrapping_add(step_wisp);
                us = us.wrapping_add(step_sliver);
                ur = ur.wrapping_add(step_ripple);
            }
        }
        let left = (cx - hw).floor().max(0.0) as usize;
        let right = ((cx + hw).ceil() as usize).min(w - 1);
        let top = (cy - hh).floor().max(0.0) as usize;
        let bottom = ((cy + hh).ceil() as usize).min(H - 1);
        let mut max_deficit = 0.0_f32;
        let mut uncovered = 0_usize;
        for y in top..=bottom {
            let row = y * w;
            for x in left..=right {
                let val = whole[row + x];
                if val < SOLID_CUTOFF {
                    uncovered += 1;
                    max_deficit = max_deficit.max(SOLID_TARGET - val);
                }
            }
        }
        let (close_boost, close_span) = if max_deficit > 0.0 {
            let mut boost = vec![0.0_f32; n];
            for y in 0..H {
                let yf = y as f32;
                let ny = yf + off_y;
                let wet = smooth(HY as f32 - 16.0, HY as f32 + 2.0, yf);
                let row_lobe = tables.veil_a.row(ny * 0.60);
                let row_puff = tables.veil_a.row(ny * 1.45);
                let row_wisp = tables.veil_b.row(ny * 1.40);
                let row_sliver = tables.veil_b.row(ny * 1.70);
                let row_ripple = tables.veil_b.row(ny * 3.10);
                let (mut ul, mut up, mut uw) = (u0_lobe, u0_puff, u0_wisp);
                let (mut us, mut ur) = (u0_sliver, u0_ripple);
                let oy = top.saturating_sub(y).max(y.saturating_sub(bottom)) as f32;
                let boost_row = &mut boost[y * w..(y + 1) * w];
                for (x, slot) in boost_row.iter_mut().enumerate() {
                    let lobe = (row_lobe.sample_fx(ul) * 2.0 - 1.0).abs();
                    let puff = (row_puff.sample_fx(up) * 2.0 - 1.0).abs();
                    let wisp = row_wisp.sample_fx(uw);
                    let cloud = lobe * 1.30 + puff * 0.42 + (wisp - 0.5) * 0.30;
                    let sliver = row_sliver.sample_fx(us);
                    let ripple = row_ripple.sample_fx(ur);
                    let streak = (sliver - 0.30) * 2.10 + (ripple - 0.5) * 0.70;
                    let rough = lerp(cloud, streak, wet).clamp(0.0, 1.3);
                    let ox = left.saturating_sub(x).max(x.saturating_sub(right)) as f32;
                    let d_out = (ox * ox + oy * oy).sqrt();
                    let falloff = smooth(26.0, 0.0, d_out + rough * 10.0 * smooth(0.0, 6.0, d_out));
                    *slot = max_deficit * falloff;
                    ul = ul.wrapping_add(step_lobe);
                    up = up.wrapping_add(step_puff);
                    uw = uw.wrapping_add(step_wisp);
                    us = us.wrapping_add(step_sliver);
                    ur = ur.wrapping_add(step_ripple);
                }
            }
            let ratio = uncovered as f32 / n as f32;
            (boost, lerp(0.07, 0.11, (ratio / 0.25).clamp(0.0, 1.0)))
        } else {
            (Vec::new(), 0.0)
        };
        Self {
            w,
            whole,
            sky_edge,
            water_edge,
            close_boost,
            close_span,
            outreach,
            spread,
            spill,
            sway,
            farthest,
        }
    }

    /// Seconds needed to softly close over an oversized app window before the veil opens.
    /// Zero when the settled dome already encloses it.
    pub(super) fn close_span(&self) -> f32 {
        self.close_span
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

    pub(super) fn spill_table(&self) -> &[f32] {
        &self.spill
    }

    pub(super) fn spread_table(&self) -> &[f32] {
        &self.spread
    }

    pub(super) fn spill_settled(&self, light_radius: f32) -> bool {
        light_radius >= self.farthest + 60.0
    }

    /// Writes how much of each cell the scene covers at `t`, and how bright the opening
    /// front burns there. Returns `true` while the opening rim is active.
    pub(super) fn update(
        &self,
        t: f32,
        close_amount: f32,
        body: &[f32],
        cover: &mut [f32],
        rim: &mut [f32],
        cover_seeded: &mut bool,
    ) -> bool {
        let mut sway = [0.0_f32; SWAY_STEPS];
        for (i, slot) in sway.iter_mut().enumerate() {
            *slot = (t * 0.9 + i as f32 / SWAY_STEPS as f32 * TAU).sin() * 0.05;
        }
        let w = self.w;
        let front = self.front(t);
        let faint = smooth(0.0, 0.09, t);
        let opening = front < self.farthest;
        let front_width = lerp(3.0, 26.0, smooth(GLIMPSE.1, self.farthest, front));
        let boost_k = if self.close_boost.is_empty() {
            0.0
        } else {
            smooth(0.0, 1.0, close_amount)
        };
        if !opening && boost_k == 0.0 && *cover_seeded {
            for cell in &self.sky_edge {
                let idx = cell.idx as usize;
                let c = if body[idx] * cell.outreach > cell.grain {
                    1.0
                } else {
                    let swayed = cell.whole + sway[cell.sway as usize & (SWAY_STEPS - 1)];
                    ((swayed * SHELVES + (cell.grain - 0.5) * 0.5).floor() / SHELVES)
                        .clamp(0.0, 1.0)
                };
                cover[idx] = c;
            }
            for cell in &self.water_edge {
                let swayed = cell.whole + sway[cell.sway as usize & (SWAY_STEPS - 1)];
                cover[cell.idx as usize] = ((swayed * SHELVES + (cell.grain - 0.5) * 0.5).floor()
                    / SHELVES)
                    .clamp(0.0, 1.0);
            }
            return false;
        }
        let sky_n = w * HY;
        for y in 0..H {
            let by = (y & 3) << 2;
            let row = y * w;
            for x in 0..w {
                let idx = row + x;
                if opening {
                    let behind = front - self.spread[idx];
                    if behind <= 0.0 {
                        cover[idx] = 0.0;
                        rim[idx] = 0.0;
                        continue;
                    }
                    let wv = if boost_k > 0.0 {
                        self.whole[idx] + self.close_boost[idx] * boost_k
                    } else {
                        self.whole[idx]
                    };
                    let mut c = 1.0;
                    if wv < SOLID_CUTOFF {
                        let grain = BAYER4[by | (x & 3)];
                        if idx < sky_n && body[idx] * self.outreach[idx] > grain {
                            c = 1.0;
                        } else {
                            let swayed = wv + sway[self.sway[idx] as usize & (SWAY_STEPS - 1)];
                            c = ((swayed * SHELVES + (grain - 0.5) * 0.5).floor() / SHELVES)
                                .clamp(0.0, 1.0);
                        }
                    }
                    rim[idx] = if behind < front_width {
                        (1.0 - behind / front_width) * c
                    } else {
                        0.0
                    };
                    cover[idx] = c * faint;
                } else {
                    let wv = if boost_k > 0.0 {
                        self.whole[idx] + self.close_boost[idx] * boost_k
                    } else {
                        self.whole[idx]
                    };
                    let mut c = 1.0;
                    if wv < SOLID_CUTOFF {
                        let grain = BAYER4[by | (x & 3)];
                        if idx < sky_n && body[idx] * self.outreach[idx] > grain {
                            c = 1.0;
                        } else {
                            let swayed = wv + sway[self.sway[idx] as usize & (SWAY_STEPS - 1)];
                            c = ((swayed * SHELVES + (grain - 0.5) * 0.5).floor() / SHELVES)
                                .clamp(0.0, 1.0);
                        }
                    }
                    rim[idx] = 0.0;
                    cover[idx] = c;
                }
            }
        }
        *cover_seeded = !(opening || boost_k > 0.0);
        opening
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
