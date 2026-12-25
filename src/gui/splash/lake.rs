//! Living rolling-swell lake reflection with a strictly centered moonglade / sunglade.
//!
//! Adapted from the `MarshGlade` / `MarshSurface` model (tiled fractal swell, body, and
//! mist fields, slope-shaded facets, row-wise independently bulging light dashes merged
//! with a `[1, 2, 6, 2, 1]` kernel, flank darkening, and 3-tier additive facet glitter),
//! layered over real-time mirrored sky/aurora luminescence with a waterline shimmer throat
//! and steep crest hairline highlights.

use super::canvas::{
    DrawCtx, HY, SharedTables, WATER_H, add_light, add_rgb, blend_px, hash2, in_out_cubic, lerp,
    mix_rgb, smooth,
};

const GLADE_SPREAD: [f32; 5] = [1.0, 2.0, 6.0, 2.0, 1.0];

pub(super) struct LakeScratch {
    sky_comp: Vec<u32>,
    center: [f32; WATER_H + 6],
    left: [f32; WATER_H + 6],
    right: [f32; WATER_H + 6],
    strength: [f32; WATER_H + 6],
    h_above: Vec<f32>,
    h_here: Vec<f32>,
    h_below: Vec<f32>,
}

impl LakeScratch {
    pub(super) fn new(w: usize) -> Self {
        Self {
            sky_comp: vec![0; w * HY],
            center: [0.0; WATER_H + 6],
            left: [0.0; WATER_H + 6],
            right: [0.0; WATER_H + 6],
            strength: [0.0; WATER_H + 6],
            h_above: vec![0.0; w + 2],
            h_here: vec![0.0; w + 2],
            h_below: vec![0.0; w + 2],
        }
    }

    pub(super) fn ensure_width(&mut self, w: usize) {
        let sky_n = w * HY;
        if self.sky_comp.len() != sky_n {
            self.sky_comp.resize(sky_n, 0);
            self.h_above.resize(w + 2, 0.0);
            self.h_here.resize(w + 2, 0.0);
            self.h_below.resize(w + 2, 0.0);
        }
    }
}

/// Filters a mirrored sky colour through the water: without it, near-white highlights
/// mixed into the dark lake turn neutral grey instead of the lake's own hue.
#[inline]
fn through_water(sky: u32, water: u32, k: f32) -> u32 {
    let channel = |shift: u32| {
        let filter = 1.0 - k + k * ((water >> shift) & 0xFF) as f32 / 255.0;
        ((((sky >> shift) & 0xFF) as f32 * filter) as u32) << shift
    };
    0xFF00_0000 | channel(16) | channel(8) | channel(0)
}

#[inline]
fn water_height(tables: &SharedTables, x: f32, r: f32, roll: f32, chop: f32) -> f32 {
    let a = tables.swell.sample(x * 0.85, r * 2.05 - roll);
    let b = tables
        .swell
        .sample(x * 0.62 + chop + 40.0, r * 3.1 - roll * 0.55 + 23.0)
        * 0.5;
    let c = tables.body.sample(x * 0.44, r * 0.95 - roll * 0.48);
    a + b + c
}

#[inline]
fn glade_breath(tables: &SharedTables, r: f32, t: f32, salt: f32) -> f32 {
    (tables.body.sample(r * 2.2 + salt * 7.0, t * 1.35 + salt) - 0.5) * 2.0
}

fn fill_height_row(out: &mut [f32], tables: &SharedTables, r: f32, roll: f32, chop: f32) {
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = water_height(tables, i as f32 - 1.0, r, roll, chop);
    }
}

pub(super) fn draw_living_lake(
    dc: &mut DrawCtx<'_>,
    scratch: &mut LakeScratch,
    t: f32,
    glade_open: f32,
) {
    let DrawCtx {
        w,
        cx,
        color,
        light,
        pal,
        tables,
        ..
    } = dc;
    let (w, cx) = (*w, *cx);
    let sky_n = w * HY;
    scratch.ensure_width(w);
    let is_day = !pal.is_night;
    let roll = t * 1.65;
    let chop = t * 0.85;
    let mist_drift = t * 4.8;

    let sky_light_k = if is_day { 0.48 } else { 0.94 };
    let tint_k = if is_day { 0.58 } else { 0.72 };
    for i in 0..sky_n {
        let sky = add_rgb(color[i], light[i], sky_light_k);
        scratch.sky_comp[i] = through_water(sky, pal.glade_soft, tint_k);
    }

    let open = glade_open.clamp(0.0, 1.0);
    let scale = 0.26 + open * 0.74;
    let water_span = (WATER_H - 1).max(1) as f32;
    let slot = (t * 0.95).floor() as i32;
    let slot_frac = smooth(0.0, 1.0, t * 0.95 - slot as f32);
    let drop_slot = (t * 1.4).floor() as i32;
    let drop_frac = t * 1.4 - drop_slot as f32;

    for ri in -2..(WATER_H as i32 + 3) {
        let i = (ri + 2) as usize;
        let rf = ri as f32;
        let rc = rf.max(0.0);
        let near = (rc / water_span).clamp(0.0, 1.0);
        let meander = (tables.body.sample(18.0, rc * 0.65 - roll * 0.45) - 0.5) * 4.2;
        let shimmer =
            0.36 + 0.64 * (0.5 + 0.5 * (rf * 1.73 + t * 4.2 + (rf * 0.61).sin() * 3.0).sin());
        let sx = cx + meander;
        let hx = water_height(tables, sx + 2.0, rc, roll, chop)
            - water_height(tables, sx - 2.0, rc, roll, chop);
        scratch.center[i] = cx + (rf * 0.80 + t * 2.8).sin() * 1.35 + meander * 0.65 + hx * 4.8;

        let base = (8.0 + near.powf(0.92) * 30.5) * scale * (0.55 + shimmer * 0.45);
        let pick_ext = |sl: i32| -> i8 {
            let h = hash2(ri, sl, pal.seed + 5);
            if h < 0.085 {
                -1
            } else if h < 0.17 {
                1
            } else {
                0
            }
        };
        let pa = pick_ext(slot);
        let pb = pick_ext(slot + 1);
        let ext_l = lerp(
            if pa < 0 { 1.68 } else { 1.0 },
            if pb < 0 { 1.68 } else { 1.0 },
            slot_frac,
        );
        let ext_r = lerp(
            if pa > 0 { 1.68 } else { 1.0 },
            if pb > 0 { 1.68 } else { 1.0 },
            slot_frac,
        );
        scratch.left[i] = (base * (1.0 + glade_breath(tables, rf, t, 1.7) * 0.68)).max(1.5) * ext_l;
        scratch.right[i] =
            (base * (1.0 + glade_breath(tables, rf, t, 7.3) * 0.68)).max(1.5) * ext_r;

        let fade = 1.0 - in_out_cubic(((near - 0.50) / 0.44).clamp(0.0, 1.0));
        let thin = if near > 0.46 {
            let chance = (near - 0.46) * 0.95;
            let da = if hash2(ri, drop_slot, pal.seed + 9) < chance {
                0.34
            } else {
                1.0
            };
            let db = if hash2(ri, drop_slot + 1, pal.seed + 9) < chance {
                0.34
            } else {
                1.0
            };
            lerp(da, db, drop_frac)
        } else {
            1.0
        };
        let row_face = water_height(tables, sx, rc - 1.0, roll, chop)
            - water_height(tables, sx, rc + 1.0, roll, chop);
        let lit = (0.88 + row_face * 0.92 - near * 0.36).clamp(0.0, 1.0);
        let throat = 1.0 + (1.0 - smooth(0.0, 0.18, near)) * 0.38;
        scratch.strength[i] =
            (fade * thin * lit * (0.58 + shimmer * 0.42) * open * throat).clamp(0.0, 1.35);
    }

    fill_height_row(&mut scratch.h_here, tables, -1.0, roll, chop);
    fill_height_row(&mut scratch.h_below, tables, 0.0, roll, chop);

    let shade_k = if is_day { 0.24 } else { 0.48 } * open;
    let soft_gain = if is_day { 0.58 } else { 0.66 };
    let mid_gain = if is_day { 0.94 } else { 1.02 };
    let mid_light_k = if is_day { 0.24 } else { 0.42 };
    let hi_light_k = if is_day { 0.32 } else { 0.64 };

    for dy in 0..WATER_H {
        std::mem::swap(&mut scratch.h_above, &mut scratch.h_here);
        std::mem::swap(&mut scratch.h_here, &mut scratch.h_below);
        fill_height_row(&mut scratch.h_below, tables, (dy + 1) as f32, roll, chop);

        let y = HY + dy;
        let dy_f = dy as f32;
        let near = dy_f / water_span;
        let row = y * w;
        let src_y = ((HY as i32 - 1) - (dy_f.powf(1.12) * 1.24).floor() as i32)
            .clamp(2, (HY - 1) as i32) as usize;
        let src_row = src_y * w;
        let base_water = mix_rgb(pal.sea_mid, pal.sea_deep, smooth(0.0, 0.58, near));
        let refl_weight = if is_day {
            lerp(0.54, 0.14, near.powf(0.65))
        } else {
            lerp(0.62, 0.16, near.powf(0.68))
        };
        // Calm, dark water behind the title block.
        let footer_velvet = smooth(131.0, 147.0, y as f32) * if is_day { 0.52 } else { 0.62 };
        let footer_ease = 1.0 - smooth(134.0, 145.0, y as f32) * 0.80;

        let gi = dy + 2;
        let axis = scratch.center[gi];
        let mut widest = 0.0_f32;
        for j in 0..5 {
            widest = widest.max(scratch.left[gi + j - 2].max(scratch.right[gi + j - 2]));
        }
        let shade_span = widest * 2.15 + 14.0;
        let glade_span = widest * 1.62 + 8.0;
        let mist_env = smooth(0.0, 4.0, dy_f) * smooth(32.0, 8.0, dy_f);
        let row_wave = (dy_f * 0.55 - t * 2.6).sin() * (0.45 + near * 1.4);

        for x in 0..w {
            let xf = x as f32;
            let face = scratch.h_above[x + 1] - scratch.h_below[x + 1]
                + (scratch.h_here[x] - scratch.h_here[x + 2]) * 0.34;
            let displace = face * (4.2 + near * 11.5) + row_wave;
            let sx = (xf + displace).round().clamp(0.0, (w - 1) as f32) as usize;
            let mut col = mix_rgb(base_water, scratch.sky_comp[src_row + sx], refl_weight);

            if face > 0.16 {
                let cap = if is_day { 0.34 } else { 0.28 };
                col = mix_rgb(
                    col,
                    pal.sea_crest,
                    ((face - 0.16) * 0.52).min(cap) * (1.0 - near * 0.45),
                );
            } else if face < -0.18 {
                col = mix_rgb(col, pal.sea_deep, ((-face - 0.18) * 0.58).min(0.42));
            }

            if mist_env > 0.01 {
                let cove = 0.48 + 0.52 * smooth(18.0, 92.0, (xf - cx).abs());
                let m = (tables.mist.sample((xf - mist_drift) * 0.34, dy_f * 0.72) - 0.5)
                    + (tables
                        .body
                        .sample(xf * 0.26 + 17.0, dy_f * 0.48 + 9.0 - t * 0.2)
                        - 0.5)
                        * 0.5;
                if m > 0.06 {
                    let cap = if is_day { 0.30 } else { 0.20 };
                    col = mix_rgb(
                        col,
                        pal.lake_mist,
                        ((m - 0.06) * 0.58).min(cap) * mist_env * cove,
                    );
                }
            }

            let dist_axis = (xf + 0.5 - axis).abs();
            if open > 0.01 && dist_axis < shade_span {
                col = mix_rgb(col, pal.sea_deep, (1.0 - dist_axis / shade_span) * shade_k);
            }
            if open > 0.01 && dy < 7 && dist_axis < 34.0 {
                let throat_a = (1.0 - dy_f / 7.0)
                    * (1.0 - dist_axis / 34.0).powf(1.9)
                    * open
                    * (0.42 + 0.58 * (face + 0.6).clamp(0.0, 1.0));
                col = add_rgb(col, pal.glade_warm, throat_a * 0.44);
            }

            if open > 0.01 && dist_axis < glade_span {
                let mut sum = 0.0_f32;
                for (j, &weight) in GLADE_SPREAD.iter().enumerate() {
                    let k = gi + j - 2;
                    let st = scratch.strength[k];
                    if st <= 0.004 {
                        continue;
                    }
                    let d = xf + 0.5 - scratch.center[k];
                    let reach = if d < 0.0 {
                        scratch.left[k]
                    } else {
                        scratch.right[k]
                    };
                    let u = d.abs() / (reach * 1.44);
                    if u < 1.0 {
                        sum += weight * (1.0 - u) * st;
                    }
                }
                let mut l = (sum / 9.0).min(1.08);
                if l > 0.008 {
                    let facet = (0.74 + (face + 0.22) * 0.86).clamp(0.32, 1.42);
                    l = (l * facet * footer_ease).clamp(0.0, 1.0);
                    let soft = l * (2.0 - l);
                    col = add_rgb(col, pal.glade_soft, soft * soft_gain);
                    if l > 0.33 {
                        let d_mid = l - 0.33;
                        col = add_rgb(col, pal.glade_warm, d_mid * mid_gain);
                        add_light(light, row + x, pal.glade_soft, d_mid * mid_light_k);
                    }
                    if l > 0.64 {
                        let d_hi = l - 0.64;
                        col = add_rgb(col, pal.glade_core, d_hi * 2.55);
                        add_light(light, row + x, pal.glade_warm, d_hi * hi_light_k);
                    }
                }
                if face > 0.24 && near < 0.68 && scratch.strength[gi] > 0.16 {
                    let reach_here = if xf + 0.5 < axis {
                        scratch.left[gi]
                    } else {
                        scratch.right[gi]
                    };
                    let flank_u = dist_axis / (reach_here * 1.58).max(4.0);
                    if flank_u > 0.45 && flank_u < 1.0 {
                        let sk = (1.0 - flank_u)
                            * smooth(0.24, 0.52, face)
                            * scratch.strength[gi]
                            * footer_ease;
                        if sk > 0.08 {
                            col = add_rgb(col, pal.glade_warm, sk * 1.15);
                            add_light(light, row + x, pal.glade_core, sk * 0.45);
                        }
                    }
                }
            }

            if footer_velvet > 0.005 {
                col = mix_rgb(col, pal.sea_deep, footer_velvet);
            }
            color[row + x] = col;
        }
    }

    let edge_span = (w as f32 * 0.34).max(84.0);
    for x in 0..w {
        let center = smooth(edge_span, 0.0, (x as f32 - cx).abs());
        let c = if center > 0.42 {
            pal.glade_warm
        } else {
            pal.glade_soft
        };
        blend_px(
            color,
            HY * w + x,
            c,
            (0.08 + center * 0.38) * (0.4 + 0.6 * open),
        );
    }
}
