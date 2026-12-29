//! Day atmosphere layers (cirrus wisps, crepuscular shafts, silver-lined cumulus banks,
//! feathered solar radiance) and shared amphitheater headland ridges.

use super::canvas::{
    CY, DrawCtx, HY, HeroPhase, MAX_W, R_DISC, add_glow_ellipse, add_light, bayer, blend_px,
    mix_rgb, sample_ramp, smooth,
};
use super::palette::WHITE;
use std::f32::consts::{PI, TAU};

pub(super) struct Cirrus {
    pub x: f32,
    pub y: f32,
    pub len: f32,
    pub arc: f32,
    pub tilt: f32,
    pub speed: f32,
}

pub(super) struct CloudLobe {
    pub cx: f32,
    pub base_y: f32,
    pub rx: f32,
    pub ry: f32,
    pub speed: f32,
    pub bump_a: f32,
    pub bump_b: f32,
}

pub(super) fn draw_cirrus(dc: &mut DrawCtx<'_>, cirrus: &[Cirrus], t: f32, vis: f32) {
    let (w, cx_mid, pal) = (dc.w, dc.cx, dc.pal);
    let span_w = (w + 100) as f32;
    for c in cirrus {
        let cx = (c.x + t * c.speed + 50.0).rem_euclid(span_w) - 50.0;
        let half = (c.len * 0.5) as i32;
        let half_f = c.len * 0.5;
        for i in -half..=half {
            let fi = i as f32;
            let u = fi / half_f;
            let env = (1.0 - u * u) * (0.62 + 0.38 * (u * 4.8 + c.y).sin());
            let px = (cx + fi).round() as i32;
            let py = (c.y + fi * c.tilt - (1.0 - u * u) * c.arc + (u * 3.2 + c.x).sin() * 0.9)
                .round() as i32;
            if px < 0 || px >= w as i32 || py < 2 || py >= (HY - 26) as i32 {
                continue;
            }
            let (pxu, pyu) = (px as usize, py as usize);
            let dx = px as f32 - cx_mid;
            let dy = py as f32 - CY;
            let sun_kiss = smooth(92.0, 22.0, (dx * dx + dy * dy).sqrt());
            let col = mix_rgb(pal.milky_or_cirrus, WHITE, sun_kiss * 0.65);
            let a = env * (0.24 + 0.16 * sun_kiss) * vis;
            if env > bayer(pxu, pyu) * 0.30 {
                blend_px(dc.color, pyu * w + pxu, col, a);
            }
            if env > 0.50 && pyu + 1 < HY {
                blend_px(dc.color, (pyu + 1) * w + pxu, pal.milky_or_cirrus, a * 0.45);
            }
        }
    }
}

pub(super) fn draw_crepuscular_shafts(dc: &mut DrawCtx<'_>, t: f32, vis: f32, flash: f32) {
    if vis <= 0.01 {
        return;
    }
    let sky_n = dc.w * HY;
    let r_max = (dc.w as f32 * 0.5).hypot(HY as f32).max(175.0);
    const SPECS: [(f32, f32, f32, f32, f32, f32); 10] = [
        (0.26, 0.1, 0.025, 0.11, 0.21, 1.12),
        (0.68, 1.4, 0.028, 0.14, 0.22, 1.05),
        (1.18, 2.8, 0.022, 0.12, 0.19, 1.24),
        (1.78, 4.1, 0.024, 0.13, 0.18, 1.18),
        (2.34, 5.0, 0.026, 0.14, 0.21, 1.08),
        (2.86, 3.6, 0.024, 0.11, 0.20, 1.16),
        (-0.34, 2.2, 0.028, 0.16, 0.16, 0.94),
        (-1.04, 0.7, 0.024, 0.13, 0.12, 1.02),
        (-2.10, 4.6, 0.024, 0.13, 0.12, 1.07),
        (-2.78, 0.9, 0.028, 0.16, 0.16, 0.96),
    ];
    let mut rays = [(0.0_f32, 0.0_f32, 0.0_f32); 10];
    for (dst, &(a0, ph, drift, rw, k0, freq)) in rays.iter_mut().zip(&SPECS) {
        *dst = (
            a0 + (t * 0.42 + ph).sin() * drift,
            rw,
            k0 * (0.78 + 0.22 * (t * freq + ph).sin()),
        );
    }
    const LUT_N: usize = 512;
    let mut ang_lut = [0.0_f32; LUT_N];
    for (slot_i, slot) in ang_lut.iter_mut().enumerate() {
        let a = slot_i as f32 * (TAU / LUT_N as f32) - PI;
        let mut acc = 0.0_f32;
        for &(ra, rw, rk) in &rays {
            let mut da = a - ra;
            if da > PI {
                da -= TAU;
            } else if da < -PI {
                da += TAU;
            }
            let aw = da.abs();
            if aw < rw {
                let p = 1.0 - aw / rw;
                acc += p * p * rk;
            }
        }
        *slot = acc;
    }
    let boost = vis * (1.0 + flash * 0.48);
    let r_min = R_DISC * 0.55;
    let inv_in = 1.0 / (R_DISC + 10.0 - r_min);
    let inv_out = 1.0 / (22.0 - r_max);
    let sr = dc.pal.shaft_color & 0xFF;
    let sg = (dc.pal.shaft_color >> 8) & 0xFF;
    let sb = (dc.pal.shaft_color >> 16) & 0xFF;
    let to_lut = LUT_N as f32 / TAU;
    let light = &mut dc.light;
    let sky_dist = dc.sky_dist;
    let sky_ang = dc.sky_ang;
    for i in 0..sky_n {
        let d = sky_dist[i];
        if d < r_min || d > r_max {
            continue;
        }
        let acc = ang_lut[(((sky_ang[i] + PI) * to_lut) as usize) & (LUT_N - 1)];
        if acc > 0.005 {
            let t0 = ((d - r_min) * inv_in).clamp(0.0, 1.0);
            let t1 = ((d - r_max) * inv_out).clamp(0.0, 1.0);
            let k = acc * (t0 * t0 * (3.0 - 2.0 * t0)) * (t1 * t1 * (3.0 - 2.0 * t1)) * boost;
            if k > 0.002 {
                let q = (k * 256.0 + 0.5) as u32;
                let dst = light[i];
                let r = (dst & 0xFF) + ((sr * q + 128) >> 8);
                let g = ((dst >> 8) & 0xFF) + ((sg * q + 128) >> 8);
                let b = ((dst >> 16) & 0xFF) + ((sb * q + 128) >> 8);
                light[i] = ((if b > 255 { 255 } else { b }) << 16)
                    | ((if g > 255 { 255 } else { g }) << 8)
                    | if r > 255 { 255 } else { r };
            }
        }
    }
}

pub(super) fn draw_cloud_bank(
    dc: &mut DrawCtx<'_>,
    bank: &[CloudLobe],
    t: f32,
    vis: f32,
    dim_back: bool,
) {
    let (w, cx_mid, pal) = (dc.w, dc.cx, dc.pal);
    let wrap_w = (w + 136) as f32;
    let hy_f = HY as f32;
    let mut top = [hy_f; MAX_W];
    let mut top2 = [hy_f; MAX_W];
    let mut base = [0.0_f32; MAX_W];
    let wf = w as f32;
    for c in bank {
        let cx = (c.cx + t * c.speed + 68.0).rem_euclid(wrap_w) - 68.0;
        if cx + c.rx < 0.0 || cx - c.rx >= wf {
            continue;
        }
        let x0 = (cx - c.rx).floor().max(0.0) as usize;
        let x1 = (cx + c.rx).ceil().min((w - 1) as f32) as usize;
        let inv_rx = 1.0 / c.rx;
        let ph_b = c.bump_b + t * 0.14;
        for x in x0..=x1 {
            let u = (x as f32 - cx) * inv_rx;
            if u.abs() >= 1.0 {
                continue;
            }
            if c.base_y > base[x] {
                base[x] = c.base_y;
            }
            let arch = (1.0 - u * u).sqrt();
            let lobe = 1.0 + 0.21 * (u * 4.4 + c.bump_a).sin() + 0.11 * (u * 8.2 + ph_b).cos();
            let ty = c.base_y - c.ry * arch * lobe;
            if ty < top[x] {
                top2[x] = top[x];
                top[x] = ty;
            } else if ty < top2[x] {
                top2[x] = ty;
            }
        }
    }
    let layer_a = vis * if dim_back { 0.82 } else { 0.96 };
    let back_bias = if dim_back { 0.08 } else { 0.0 };
    let col_top1 = mix_rgb(pal.warm_accent, WHITE, 0.72);
    let fade_start = HY.saturating_sub(4);
    for x in 0..w {
        let y_top = (top[x].round() as i32).max(8) as usize;
        let y_bot = (base[x].round() as i32).clamp(0, (HY - 1) as i32) as usize;
        if y_top >= y_bot {
            continue;
        }
        let xf = x as f32;
        let span = (y_bot - y_top).max(1) as f32;
        let inv_span = 1.0 / span;
        let y_inner = top2[x].round() as usize;
        let has_inner = y_inner > y_top + 2 && y_inner + 1 < y_bot;
        let dx = xf - cx_mid;
        let dy = y_top as f32 - CY;
        let silver = smooth(96.0, 30.0, (dx * dx + dy * dy).sqrt());
        let col_top = mix_rgb(pal.cloud[3], WHITE, 0.50 + 0.50 * silver);
        let col_in0 = mix_rgb(pal.cloud[2], pal.cloud[3], 0.42 + silver * 0.38);
        let silver_boost = silver * 0.26;
        let silver_glow = silver * 0.48 * vis;

        for y in y_top..=y_bot {
            let idx = y * w + x;
            let height_u = 1.0 - (y - y_top) as f32 * inv_span;
            let col = if y == y_top {
                col_top
            } else if y == y_top + 1 && silver > 0.22 {
                col_top1
            } else if has_inner && y == y_inner {
                col_in0
            } else if has_inner && y == y_inner + 1 {
                pal.cloud[1]
            } else {
                let d = (bayer(x, y) - 0.5) * 0.14;
                sample_ramp(&pal.cloud, height_u * (0.88 + silver_boost) - back_bias, d)
            };
            let a = if y >= fade_start {
                layer_a * smooth(hy_f, fade_start as f32, y as f32)
            } else {
                layer_a
            };
            blend_px(dc.color, idx, col, a);
            dc.body[idx] = 1.0;
            if y <= y_top + 1 && silver > 0.24 {
                add_light(dc.light, idx, WHITE, silver_glow);
            }
        }
    }
}

/// Warms a colour by holding back its green and blue.
fn deepen(col: u32, green: f32, blue: f32) -> u32 {
    let g = (((col >> 8) & 0xFF) as f32 * green) as u32;
    let b = (((col >> 16) & 0xFF) as f32 * blue) as u32;
    (col & 0xFF00_00FF) | (b << 16) | (g << 8)
}

pub(super) fn draw_solar_radiance(dc: &mut DrawCtx<'_>, phase: HeroPhase) {
    let DrawCtx {
        w,
        cx,
        color,
        light,
        sky_dist,
        pal,
        ..
    } = dc;
    let (w, cx) = (*w, *cx);
    let HeroPhase {
        t,
        align_u,
        unfurl,
        flash,
    } = phase;
    let r = R_DISC;
    let pulse = 0.94 + 0.06 * (t * 2.2).sin();
    add_glow_ellipse(
        light,
        w,
        (cx, CY + 4.0),
        (118.0 * unfurl, 48.0 * unfurl),
        pal.warm_accent,
        0.24 * align_u + flash * 0.22,
    );
    add_glow_ellipse(
        light,
        w,
        (cx, CY),
        (68.0 * unfurl, 32.0 * unfurl),
        WHITE,
        0.30 * pulse + flash * 0.34,
    );

    let flare_w = (92.0 * unfurl).max(1.0);
    let cy_u = CY as usize;
    let x0 = (cx - flare_w).floor().max(0.0) as usize;
    let x1 = (cx + flare_w).ceil().min((w - 1) as f32) as usize;
    for x in x0..=x1 {
        let u = (x as f32 - cx).abs() / flare_w;
        let a = (1.0 - u).powf(2.2) * (0.34 * pulse + flash * 0.58) * align_u;
        add_light(light, cy_u * w + x, WHITE, a);
        add_light(light, (cy_u - 1) * w + x, pal.warm_accent, a * 0.48);
        add_light(light, (cy_u + 1) * w + x, pal.warm_accent, a * 0.48);
    }

    // The sun ignites white-hot, then cools into a solid warm disc that seats the `G`
    // the way the eclipsed moon does at night.
    let heat = (1.0 - align_u).max(flash).clamp(0.0, 1.0);
    let body = [
        deepen(pal.warm_accent, 0.86, 0.56),
        deepen(pal.warm_accent, 0.94, 0.78),
        pal.warm_accent,
        WHITE,
    ];
    let halo_col = mix_rgb(pal.corona[5], pal.warm_accent, 0.6);
    let outer = r + 9.0;
    let sx0 = (cx - outer).floor().max(0.0) as usize;
    let sx1 = (cx + outer).ceil().min((w - 1) as f32) as usize;
    let sy0 = (CY - outer).floor().max(0.0) as usize;
    let sy1 = (CY + outer).ceil().min((HY - 1) as f32) as usize;
    for y in sy0..=sy1 {
        let row = y * w;
        let height_u = 0.5 - (y as f32 - CY) / (2.0 * r);
        for x in sx0..=sx1 {
            let idx = row + x;
            let d = sky_dist[idx];
            if d > outer {
                continue;
            }
            if d > r + 0.15 {
                let fall = 1.0 - (d - r) / (outer - r);
                blend_px(color, idx, halo_col, fall * fall * 0.62);
                add_light(light, idx, WHITE, fall * fall * 0.30);
                continue;
            }
            let rim = d > r - 1.1;
            let dither = (bayer(x, y) - 0.5) * 0.16;
            let surface = sample_ramp(&body, height_u * 0.92, dither);
            color[idx] = mix_rgb(surface, WHITE, heat.max(if rim { 0.80 } else { 0.0 }));
            light[idx] = 0;
            add_light(
                light,
                idx,
                WHITE,
                heat * 0.60 + if rim { 0.34 } else { 0.0 },
            );
        }
    }
}

pub(super) fn draw_ridges(dc: &mut DrawCtx<'_>, ridge_far: &[usize], ridge_near: &[usize]) {
    let (w, cx, pal) = (dc.w, dc.cx, dc.pal);
    let wing = (w as f32 * 0.5).max(125.0);
    for x in 0..w {
        let yf = ridge_far[x];
        let yn = ridge_near[x];
        let fh = HY.saturating_sub(yf);
        let nh = HY.saturating_sub(yn);
        let dist = (x as f32 - cx).abs();
        let center_lit = smooth(wing * 0.688, 18.0, dist);
        if fh > 0 {
            let rk = center_lit * smooth(0.0, 3.2, fh as f32);
            for y in yf..HY {
                let idx = y * w + x;
                dc.color[idx] = if y == yf && rk > 0.10 {
                    mix_rgb(pal.ridge_far, pal.ridge_rim, rk * 0.46)
                } else {
                    pal.ridge_far
                };
                dc.light[idx] = 0;
                dc.body[idx] = 1.0;
            }
        }
        if nh > 0 {
            let rk = center_lit * smooth(0.0, 3.2, nh as f32);
            for y in yn..HY {
                let idx = y * w + x;
                let rim = y == yn && rk > 0.10;
                dc.color[idx] = if rim {
                    mix_rgb(pal.ridge_near, pal.ridge_rim, 0.25 + rk * 0.68)
                } else {
                    pal.ridge_near
                };
                dc.light[idx] = 0;
                dc.body[idx] = 1.0;
                if rim {
                    add_light(dc.light, idx, pal.ridge_rim, rk * 0.44);
                }
            }
        }
        let haze_k = smooth(wing * 0.896, 0.0, dist);
        let hc = if pal.is_night {
            pal.glade_soft
        } else {
            pal.warm_accent
        };
        add_light(dc.light, (HY - 1) * w + x, hc, 0.10 + 0.26 * haze_k);
        add_light(dc.light, (HY - 2) * w + x, hc, 0.05 + 0.14 * haze_k);
    }
}
