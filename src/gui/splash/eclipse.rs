//! Night total eclipse with dipole-bent equatorial solar-wind plumes and diamond ring flare.

use super::canvas::{
    BEAD_BASE, CY, DrawCtx, HY, HeroPhase, R_DISC, add_glow_disc, add_glow_ellipse, add_light,
    bayer, blend_px, mix_rgb, sample_ramp, smooth,
};
use super::palette::WHITE;
use std::f32::consts::PI;

pub(super) struct Plume {
    pub a: f32,
    pub len: f32,
    pub bend: f32,
    pub wave: f32,
    pub phase: f32,
    pub speed: f32,
    pub bright: f32,
    pub thick: f32,
}

pub(super) fn draw_eclipse(dc: &mut DrawCtx<'_>, plumes: &[Plume], phase: HeroPhase) {
    let DrawCtx {
        w,
        cx,
        color,
        light,
        sky_ang,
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
    let mx = cx + (1.0 - align_u) * -14.0;
    let my = CY + (1.0 - align_u) * 2.4;

    add_glow_ellipse(
        light,
        w,
        (cx, CY),
        (r * 4.2, r * 2.1),
        pal.corona[2],
        0.30 * (0.4 + 0.6 * unfurl),
    );
    add_glow_ellipse(
        light,
        w,
        (cx, CY),
        (r * 2.5, r * 1.55),
        pal.corona[4],
        0.34 * (0.4 + 0.6 * unfurl) + flash * 0.40,
    );

    for s in plumes {
        let sway = (t * s.speed + s.phase).sin() * 0.038;
        let len = s.len * unfurl * (0.92 + 0.08 * (t * s.speed * 1.35 + s.phase).sin());
        let steps = (len * 1.45).ceil().max(1.0) as usize;
        let denom = (steps.saturating_sub(1)).max(1) as f32;
        for i in 0..steps {
            let d = (i as f32 / denom) * len;
            let u = d / len.max(1.0);
            let ripple = (d * s.wave - t * 2.4 + s.phase).sin() * 0.045 * u;
            let a = s.a + sway + s.bend * d * d + ripple;
            let (sa, ca) = a.sin_cos();
            let px = cx + ca * (r - 0.6 + d);
            let py = CY + sa * (r - 0.6 + d);
            let xi = px.round() as i32;
            let yi = py.round() as i32;
            if xi < 1 || xi >= (w - 1) as i32 || yi < 1 || yi >= (HY - 1) as i32 {
                continue;
            }
            let fall = (1.0 - u).powf(1.65) * s.bright;
            let col = sample_ramp(
                &pal.corona,
                1.0 - u * 0.85,
                (bayer(xi as usize, yi as usize) - 0.5) * 0.14,
            );
            let idx = yi as usize * w + xi as usize;
            blend_px(color, idx, col, fall * 0.44);
            add_light(light, idx, col, fall * 0.56);
            if s.thick * (1.0 - u * 0.78) > 0.92 {
                let x2 = (px - sa).round() as i32;
                let y2 = (py + ca).round() as i32;
                if (0..w as i32).contains(&x2) && (0..HY as i32).contains(&y2) {
                    let slot = (((1.0 - u) * 5.0) as usize).max(2);
                    add_light(
                        light,
                        y2 as usize * w + x2 as usize,
                        pal.corona[slot],
                        fall * 0.24,
                    );
                }
            }
        }
    }

    const CORONA_LUT_N: usize = 512;
    let mut corona_thick_lut = [0.0_f32; CORONA_LUT_N];
    let unfurl_k = 0.45 + 0.55 * unfurl;
    for (i, slot) in corona_thick_lut.iter_mut().enumerate() {
        let a = i as f32 * (std::f32::consts::TAU / CORONA_LUT_N as f32) - PI;
        let fine = 0.72
            + 0.18 * (a * 19.0 + (a * 5.0).sin() * 2.2 + t * 0.9).cos()
            + 0.12 * (a * 35.0 - t * 1.5).cos();
        *slot = (4.2 + 6.4 * a.cos().abs().powf(1.3)) * unfurl_k * fine;
    }
    let to_corona_lut = CORONA_LUT_N as f32 / std::f32::consts::TAU;
    let outer_r = (r + 12.0 * (0.5 + 0.5 * unfurl)).ceil();
    let x0 = (cx - outer_r).floor().max(0.0) as usize;
    let x1 = (cx + outer_r).ceil().min((w - 1) as f32) as usize;
    let y0 = (CY - outer_r).floor().max(0.0) as usize;
    let y1 = (CY + outer_r).ceil().min((HY - 1) as f32) as usize;
    for y in y0..=y1 {
        let row = y * w;
        for x in x0..=x1 {
            let idx = row + x;
            let d = sky_dist[idx];
            if d < r - 1.2 || d > outer_r {
                continue;
            }
            let a = sky_ang[idx];
            let thick =
                corona_thick_lut[(((a + PI) * to_corona_lut) as usize) & (CORONA_LUT_N - 1)];
            let u = (d - (r - 0.7)) / thick;
            if !(0.0..1.0).contains(&u) {
                continue;
            }
            let intensity = (1.0 - u).powf(1.9);
            let col = sample_ramp(&pal.corona, 1.0 - u * 0.80, (bayer(x, y) - 0.5) * 0.14);
            blend_px(color, idx, col, (intensity * 0.84).min(1.0));
            add_light(light, idx, col, intensity * 0.72);
        }
    }

    if align_u < 0.995 {
        let sr = r - 0.35;
        let sx0 = (cx - sr).floor().max(0.0) as usize;
        let sx1 = (cx + sr).ceil().min((w - 1) as f32) as usize;
        let sy0 = (CY - sr).floor().max(0.0) as usize;
        let sy1 = (CY + sr).ceil().min((HY - 1) as f32) as usize;
        for y in sy0..=sy1 {
            let row = y * w;
            let mdy = y as f32 - my;
            let mdy2 = mdy * mdy;
            for x in sx0..=sx1 {
                let mdx = x as f32 - mx;
                if sky_dist[row + x] <= sr && mdx * mdx + mdy2 > (r - 0.45) * (r - 0.45) {
                    color[row + x] = WHITE;
                    add_light(light, row + x, pal.warm_accent, 0.98);
                }
            }
        }
    }

    let mr = (r + 1.0).ceil();
    let bead_a = BEAD_BASE + (t * 0.55).sin() * 0.032;
    let (bsa, bca) = bead_a.sin_cos();
    let bx = cx + bca * (r + 0.15);
    let by = CY + bsa * (r + 0.15);
    let mx0 = (mx - mr).floor().max(0.0) as usize;
    let mx1 = (mx + mr).ceil().min((w - 1) as f32) as usize;
    let my0 = (my - mr).floor().max(0.0) as usize;
    let my1 = (my + mr).ceil().min((HY - 1) as f32) as usize;
    for y in my0..=my1 {
        let dy = y as f32 - my;
        let dy2 = dy * dy;
        let row = y * w;
        for x in mx0..=mx1 {
            let dx = x as f32 - mx;
            let d2 = dx * dx + dy2;
            if d2 > (r + 0.15) * (r + 0.15) {
                continue;
            }
            let d = d2.sqrt();
            let idx = row + x;
            light[idx] = 0;
            if d > r - 1.1 {
                let sun_rim = ((dx * bca + dy * bsa) / (d + 1e-4)).max(0.0);
                let rim_col = if sun_rim > 0.62 {
                    WHITE
                } else {
                    mix_rgb(pal.corona[4], pal.corona[7], sun_rim * 0.72 + 0.18)
                };
                color[idx] = rim_col;
                add_light(light, idx, rim_col, 0.40 + 0.58 * sun_rim);
            } else {
                let opp = (-(dx * bca + dy * bsa) / (r + 1e-4)).max(0.0);
                let limb = smooth(r * 0.48, r - 1.4, d) * opp;
                color[idx] = if limb > bayer(x, y) * 0.82 {
                    pal.earthshine
                } else {
                    pal.word_outline
                };
            }
        }
    }

    let bead_k = smooth(0.66, 1.0, align_u) * (0.90 + 0.10 * (t * 4.8).sin()) + flash * 1.15;
    if bead_k > 0.02 {
        add_glow_disc(
            light,
            w,
            bx,
            by,
            14.0 + flash * 14.0,
            pal.corona[5],
            0.48 * bead_k.min(1.5),
        );
        add_glow_disc(
            light,
            w,
            bx,
            by,
            6.0 + flash * 5.0,
            pal.warm_accent,
            0.88 * bead_k.min(1.4),
        );
        const RAYS: [(f32, f32); 8] = [
            (0.0, 17.5),
            (PI, 14.5),
            (PI * 0.5, 10.0),
            (-PI * 0.5, 11.2),
            (0.74, 6.2),
            (-2.40, 5.6),
            (-0.74, 7.6),
            (2.40, 5.2),
        ];
        for (ang, base_len) in RAYS {
            let len =
                base_len * (0.76 + 0.38 * bead_k) * (0.93 + 0.07 * (t * 6.8 + ang * 3.0).sin());
            let (sa, ca) = ang.sin_cos();
            let steps = (len * 1.4).ceil().max(1.0) as usize;
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let px = (bx + ca * u * len).round() as i32;
                let py = (by + sa * u * len).round() as i32;
                if !(0..w as i32).contains(&px) || !(0..HY as i32).contains(&py) {
                    continue;
                }
                let a = (1.0 - u).powf(1.62) * bead_k.min(1.0);
                let col = if u < 0.44 { WHITE } else { pal.warm_accent };
                let idx = py as usize * w + px as usize;
                blend_px(color, idx, col, a);
                add_light(light, idx, col, a * 0.92);
            }
        }
        let bxi = bx.round() as i32;
        let byi = by.round() as i32;
        for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
            let px = bxi + dx;
            let py = byi + dy;
            if (0..w as i32).contains(&px) && (0..HY as i32).contains(&py) {
                color[py as usize * w + px as usize] = WHITE;
            }
        }
    }
}
