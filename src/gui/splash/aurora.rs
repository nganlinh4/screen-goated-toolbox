//! Three-curtain folded night aurora adapted from `pixelfx/src/fx/weather/aurora.js` (MIT).

use super::aurora_styles::curtains_for;
use super::canvas::{
    BASE_W, BAYER4, DrawCtx, HY, SKY_LIFT, add_light, blend_px, box_blur_grid, smooth, to_fx,
};
use std::f32::consts::TAU;

pub(super) struct AuroraScratch {
    pub intensity: Vec<f32>,
    pub height_v: Vec<f32>,
    hw: usize,
    hh: usize,
    bloom_in: Vec<f32>,
    pub bloom: Vec<f32>,
    pub blur_tmp: Vec<f32>,
    pub rays: Vec<PeakRay>,
    prev_y_min: usize,
    prev_y_max: usize,
}

pub(super) struct PeakRay {
    x: i32,
    hem: i32,
    h: f32,
    k: f32,
}

impl AuroraScratch {
    pub(super) fn new(w: usize) -> Self {
        let (sky_n, hw, hh) = (w * HY, w.div_ceil(2), HY.div_ceil(2));
        Self {
            intensity: vec![0.0; sky_n],
            height_v: vec![0.0; sky_n],
            hw,
            hh,
            bloom_in: vec![0.0; hw * hh],
            bloom: vec![0.0; hw * hh],
            blur_tmp: vec![0.0; hw * hh],
            rays: Vec::with_capacity(96),
            prev_y_min: 0,
            prev_y_max: HY.saturating_sub(1),
        }
    }
}

pub(super) fn draw_aurora(
    dc: &mut DrawCtx<'_>,
    aurora_mid: &[u32; 7],
    scratch: &mut AuroraScratch,
    t: f32,
    vis: f32,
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
    let color: &mut [u32] = color;
    let light: &mut [u32] = light;
    let field = &tables.aurora_noise;
    let u_off = (pal.seed as f32 * 37.0) % 256.0;
    let v_off = (pal.seed as f32 * 53.0) % 128.0;
    if scratch.prev_y_min <= scratch.prev_y_max {
        let clear_start = scratch.prev_y_min * w;
        let clear_end = ((scratch.prev_y_max + 1).min(HY)) * w;
        scratch.intensity[clear_start..clear_end].fill(0.0);
        scratch.height_v[clear_start..clear_end].fill(0.0);
    }
    scratch.rays.clear();

    let period = 10.0_f32;
    let cyc = |c: f32, ph: f32| TAU * c * t / period + ph;
    let breath = (0.82 + 0.18 * cyc(1.0, -0.9).sin()) * vis;
    let fast = 256.0 * 1.8 * t / period;
    let slow = 256.0 * 0.9 * t / period;
    let span = w as f32 * 0.5 + 42.0;
    let slope_scale = (BASE_W as f32 / w as f32).min(1.0);
    let curtains = curtains_for(pal.aurora_style);
    let mut y_min = HY;
    let mut y_max = 0_usize;

    for (n_idx, c) in curtains.iter().enumerate() {
        let n = n_idx as f32;
        let row_r1 = field.row(10.0 + n * 30.0 + v_off);
        let row_r2 = field.row(50.0 + n * 13.0 + v_off);
        let row_patch = field.row(80.0 + n * 9.0 + v_off);
        let s0 = c.s0.min(-span);
        let s1 = c.s1.max(span);
        let step_r1 = (c.s_mul * 0.5 * 65536.0).round() as u32;
        let step_r2 = (c.s_mul * 0.86 * 0.5 * 65536.0).round() as u32;
        let step_p = (0.75_f32 * 0.5 * 65536.0).round() as u32;
        let mut ur1 = to_fx(s0 * c.s_mul - fast + n * 40.0 + u_off);
        let mut ur2 = to_fx(s0 * (c.s_mul * 0.86) + fast * 0.72 + n * 90.0 + u_off);
        let mut up = to_fx(s0 * 0.75 + slow + n * 17.0 + u_off);
        let ph_fold = cyc(c.c[0], n * 2.1 + pal.seed as f32 * 0.1);
        let ph_52 = cyc(c.c[2], n);
        let ph_amp = cyc(c.c[1], n * 1.7);
        let ph_rip = cyc(6.0, n);
        let (inv_flam, inv_lam, c_slope, c_y) = (
            TAU / c.flam,
            TAU / c.lam,
            c.slope * slope_scale,
            c.y + SKY_LIFT as f32,
        );
        let (mut p1, mut p2, mut last_x) = (0.0_f32, 0.0_f32, -999.0_f32);
        let (prof, intensity, height_v) = (
            &tables.aur_prof,
            &mut scratch.intensity,
            &mut scratch.height_v,
        );
        let sin_lut = &tables.sin;
        let mut s = s0;
        while s < s1 {
            let x = cx
                + s
                + c.fold * sin_lut.sample(s * inv_flam + ph_fold)
                + 4.5 * sin_lut.sample(s * (TAU / 52.0) + ph_52);
            if x >= -2.0 && x < (w + 1) as f32 {
                let r1 = ((row_r1.sample_fx(ur1) - 0.36) * 3.3).clamp(0.0, 1.0);
                let patch = row_patch.sample_fx(up);
                let e0 = ((s - s0) * (1.0 / 42.0)).clamp(0.0, 1.0);
                let e1 = ((s1 - s) * (1.0 / 46.0)).clamp(0.0, 1.0);
                let cu = (((x - cx).abs() - 16.0) * (1.0 / 46.0)).clamp(0.0, 1.0);
                let k = c.k
                    * (e0 * e0 * (3.0 - 2.0 * e0))
                    * (e1 * e1 * (3.0 - 2.0 * e1))
                    * breath
                    * (0.58 + 0.42 * (cu * cu * (3.0 - 2.0 * cu)))
                    * (0.22 + 0.78 * r1)
                    * (0.38 + 1.38 * (patch - 0.24).max(0.0));
                if k >= 0.01 {
                    let hem = c_y
                        + c_slope * s
                        + c.amp * sin_lut.sample(s * inv_lam + ph_amp)
                        + c.rip * sin_lut.sample(s * (TAU / 21.0) - ph_rip);
                    let r2 = ((row_r2.sample_fx(ur2) - 0.34) * 3.1).clamp(0.0, 1.0);
                    let h = c.height * (0.48 + 0.72 * r2) * (0.76 + 0.48 * patch);
                    if p1 > 0.70 && p1 >= p2 && p1 >= r1 && (x - last_x).abs() > 2.1 && k > 0.24 {
                        scratch.rays.push(PeakRay {
                            x: x.round() as i32,
                            hem: hem.round() as i32 - 1,
                            h: h * 0.90,
                            k: (k * 0.86).min(0.88),
                        });
                        last_x = x;
                    }
                    p2 = p1;
                    p1 = r1;
                    let xi = x.floor() as i32;
                    if (-1..w as i32).contains(&xi) {
                        let fr = x - xi as f32;
                        let top = (hem - h).floor().max(0.0) as usize;
                        let bot = (hem.floor() as i32 + 3).clamp(0, (HY - 1) as i32) as usize;
                        if top <= bot {
                            y_min = y_min.min(top);
                            y_max = y_max.max(bot);
                        }
                        let inv = 1.0 / h.max(1.0);
                        let (k0, k1) = (k * 0.5 * (1.0 - fr), k * 0.5 * fr);
                        let mut v = (hem - 0.5 - top as f32) * inv;
                        let (has_l, has_r) = (xi >= 0, xi + 1 < w as i32);
                        let mut o = top * w + xi.max(0) as usize;
                        if has_l && has_r {
                            let hem_row = (hem - 0.5).floor() as isize;
                            let split = hem_row.clamp(top as isize - 1, bot as isize);
                            let end_idx = bot * w + xi as usize + 1;
                            if end_idx < intensity.len() {
                                if split >= top as isize {
                                    let above_end = split as usize;
                                    let mut v200 = v * 200.0;
                                    let dv200 = inv * 200.0;
                                    for _ in top..=above_end {
                                        let pi = if v200 <= 0.0 {
                                            0
                                        } else {
                                            (v200 as usize).min(200)
                                        };
                                        let pr = prof[pi];
                                        if pr > 0.0 {
                                            let hv = (v + c.hue).clamp(0.0, 1.0);
                                            let (a0, a1) = (k0 * pr, k1 * pr);
                                            intensity[o] += a0;
                                            height_v[o] += a0 * hv;
                                            intensity[o + 1] += a1;
                                            height_v[o + 1] += a1 * hv;
                                        }
                                        v -= inv;
                                        v200 -= dv200;
                                        o += w;
                                    }
                                }
                                let below_start = (split + 1).max(top as isize) as usize;
                                if below_start <= bot {
                                    for _ in below_start..=bot {
                                        let pv = 0.48 + v * h * 0.16;
                                        if pv > 0.0 {
                                            let hv = (v + c.hue).clamp(0.0, 1.0);
                                            let (a0, a1) = (k0 * pv, k1 * pv);
                                            intensity[o] += a0;
                                            height_v[o] += a0 * hv;
                                            intensity[o + 1] += a1;
                                            height_v[o + 1] += a1 * hv;
                                        }
                                        v -= inv;
                                        o += w;
                                    }
                                }
                            }
                        } else if has_l || has_r {
                            let ak = if has_l { k0 } else { k1 };
                            for _ in top..=bot {
                                let pr = if v >= 0.0 {
                                    prof[((v * 200.0) as usize).min(200)]
                                } else {
                                    (0.48 + v * h * 0.16).max(0.0)
                                };
                                if pr > 0.0 {
                                    let a = ak * pr;
                                    intensity[o] += a;
                                    height_v[o] += a * (v + c.hue).clamp(0.0, 1.0);
                                }
                                v -= inv;
                                o += w;
                            }
                        }
                    }
                }
            }
            ur1 = ur1.wrapping_add(step_r1);
            ur2 = ur2.wrapping_add(step_r2);
            up = up.wrapping_add(step_p);
            s += 0.5;
        }
    }

    scratch.prev_y_min = y_min;
    scratch.prev_y_max = y_max;
    let (hw, hh) = (scratch.hw, scratch.hh);
    let (hy0, hy1) = if y_min <= y_max && y_min < HY {
        let (hy0, hy1) = (y_min >> 1, y_max.min(HY - 1) >> 1);
        for hy in hy0..=hy1 {
            let y0 = hy * 2;
            let y1 = (y0 + 1).min(HY - 1);
            let r0 = &scratch.intensity[y0 * w..y0 * w + w];
            let r1 = &scratch.intensity[y1 * w..y1 * w + w];
            let dst = &mut scratch.bloom_in[hy * hw..hy * hw + hw];
            for (hx, slot) in dst.iter_mut().enumerate().take(hw) {
                let x0 = hx * 2;
                let x1 = (x0 + 1).min(w - 1);
                *slot = 0.25 * (r0[x0] + r0[x1] + r1[x0] + r1[x1]);
            }
        }
        box_blur_grid(
            hw,
            hh,
            &scratch.bloom_in,
            &mut scratch.blur_tmp,
            &mut scratch.bloom,
            2,
            hy0,
            hy1,
        );
        (hy0, hy1)
    } else {
        (1, 0)
    };
    let low = &pal.aurora_low;
    let up = &pal.aurora_up;
    if hy0 <= hy1 {
        let out0 = hy0.saturating_sub(2) * 2;
        let out1 = ((hy1 + 2).min(hh - 1) * 2 + 1).min(HY.saturating_sub(3));
        for y in out0..=out1 {
            let row = y * w;
            let int_row = &scratch.intensity[row..row + w];
            let hv_row = &scratch.height_v[row..row + w];
            let col_row = &mut color[row..row + w];
            let lgt_row = &mut light[row..row + w];
            let bloom_row = &scratch.bloom[(y >> 1) * hw..(y >> 1) * hw + hw];
            let by = (y & 3) << 2;
            let h_fade = smooth((HY - 1) as f32, (HY - 14) as f32, y as f32);
            for xi in 0..w {
                let raw_full = int_row[xi];
                let bl_raw = bloom_row[xi >> 1];
                if raw_full < 0.03 && bl_raw <= 0.015 {
                    continue;
                }
                let raw = raw_full * h_fade;
                let bl = bl_raw * h_fade;
                let mut lk = if bl > 0.015 {
                    (bl * 0.56).min(0.38)
                } else {
                    0.0
                };
                let mut l_col = low[4];
                if raw >= 0.03 {
                    let e = (raw * 1.48) / (1.0 + raw * 1.48);
                    let v = hv_row[xi] / (raw_full + 1e-6);
                    let bay = BAYER4[by | (xi & 3)];
                    let th = if e > 0.44 { bay * 0.065 } else { 0.0 };
                    let mut lv = if e > 0.85 + th {
                        6
                    } else if e > 0.71 + th {
                        5
                    } else if e > 0.55 + th {
                        4
                    } else if e > 0.39 + th {
                        3
                    } else if e > 0.23 {
                        2
                    } else {
                        1
                    };
                    if v > 0.36 && lv > 5 {
                        lv = 5;
                    }
                    let col = if v < 0.24 {
                        low[lv]
                    } else if v < 0.45 {
                        aurora_mid[lv]
                    } else {
                        up[lv]
                    };
                    if lv >= 3 {
                        let a = ((e - 0.28) * 1.95).clamp(0.0, 1.0);
                        let ka = if lv < 5 {
                            a * 0.86
                        } else if a >= 1.0 || a > bay {
                            0.94
                        } else {
                            0.0
                        };
                        if ka > 0.003 {
                            let dst = col_row[xi];
                            let ti = (ka * 256.0) as i32;
                            let r = (dst & 0xFF) as i32
                                + ((((col & 0xFF) as i32 - (dst & 0xFF) as i32) * ti) >> 8);
                            let g = ((dst >> 8) & 0xFF) as i32
                                + (((((col >> 8) & 0xFF) as i32 - ((dst >> 8) & 0xFF) as i32)
                                    * ti)
                                    >> 8);
                            let b = ((dst >> 16) & 0xFF) as i32
                                + (((((col >> 16) & 0xFF) as i32 - ((dst >> 16) & 0xFF) as i32)
                                    * ti)
                                    >> 8);
                            col_row[xi] =
                                0xFF00_0000 | ((b as u32) << 16) | ((g as u32) << 8) | r as u32;
                        }
                    }
                    l_col = if v < 0.30 {
                        low[4]
                    } else if v < 0.50 {
                        aurora_mid[4]
                    } else {
                        up[4]
                    };
                    lk += e * if lv >= 3 { 0.30 } else { 0.74 };
                }
                if lk > 0.004 {
                    let dst = lgt_row[xi];
                    let q = (lk * 256.0 + 0.5) as u32;
                    let r = (dst & 0xFF) + (((l_col & 0xFF) * q + 128) >> 8);
                    let g = ((dst >> 8) & 0xFF) + ((((l_col >> 8) & 0xFF) * q + 128) >> 8);
                    let b = ((dst >> 16) & 0xFF) + ((((l_col >> 16) & 0xFF) * q + 128) >> 8);
                    lgt_row[xi] = ((if b > 255 { 255 } else { b }) << 16)
                        | ((if g > 255 { 255 } else { g }) << 8)
                        | if r > 255 { 255 } else { r };
                }
            }
        }
    }

    for r in &scratch.rays {
        if !(0..w as i32).contains(&r.x) {
            continue;
        }
        let rx = r.x as usize;
        let count = r.h.round() as i32;
        for j in 1..count {
            let py = r.hem - j;
            if py < 0 {
                break;
            }
            if py >= (HY - 3) as i32 {
                continue;
            }
            let u = j as f32 / count as f32;
            let rc = if u < 0.34 {
                low[5]
            } else if u < 0.58 {
                aurora_mid[5]
            } else {
                up[5]
            };
            let a = r.k * (1.0 - u).powf(1.32) * 0.72;
            let idx = py as usize * w + rx;
            blend_px(color, idx, rc, a);
            add_light(light, idx, rc, a * 0.42);
        }
        if (0..(HY - 3) as i32).contains(&r.hem) {
            let idx = r.hem as usize * w + rx;
            blend_px(color, idx, low[6], (r.k * 0.95).min(1.0));
            add_light(light, idx, low[6], r.k * 0.75);
        }
    }
}
