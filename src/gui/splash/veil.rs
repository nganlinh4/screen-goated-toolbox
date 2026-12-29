//! Domain-warped fluid wind-parted exit veil and premultiplied RGBA compositing.

use super::canvas::{
    BASE_W, BAYER4, H, HY, SharedTables, T_VEIL_SPAN, lerp, mix_rgb, smooth, to_fx,
};
use super::goat;
use super::outline::Outline;
use super::palette::{Palette, WHITE};
use eframe::egui::Color32;

pub(super) const VEIL_START: f32 = -0.14;
pub(super) const VEIL_END: f32 = 1.12;
/// Upper bound on `exit_elapsed` while waiting for the app window to uncloak.
/// `veil_progress(Some(T_VEIL_HOLD))` stays below `0.0`, keeping the veil closed.
pub(super) const T_VEIL_HOLD: f32 = 0.15;

/// Progress of the veil at which it reaches the leaping goat.
const GOAT_TAKEN: f32 = 0.24;

pub(super) fn veil_progress(exit_elapsed: Option<f32>) -> f32 {
    match exit_elapsed {
        Some(e) => {
            // Gathers speed and keeps it, so the last of the scene is flung off screen.
            let u = (e.max(0.0) / T_VEIL_SPAN).clamp(0.0, 1.0);
            let parted = if u < 0.5 { 2.0 * u * u } else { 2.0 * u - 0.5 };
            lerp(VEIL_START, VEIL_END, parted.min(1.0))
        }
        None => VEIL_START,
    }
}

pub(super) fn build_veil_map(w: usize, pal: &Palette, tables: &SharedTables) -> Vec<f32> {
    let mut map = vec![0.0_f32; w * H];
    let mut v_min = f32::INFINITY;
    let mut v_max = f32::NEG_INFINITY;
    let cx = w as f32 * 0.5;
    let rx_span = w as f32 * (146.0 / BASE_W as f32);
    let tilt = if pal.is_night { -0.14 } else { -0.10 };
    let off_x = (pal.seed as f32 * 19.3) % 128.0;
    let off_y = (pal.seed as f32 * 31.7) % 128.0;
    let step_w = (0.46_f32 * 0.72 * 65536.0).round() as u32;
    let wx_start = to_fx(off_x * 0.72);
    let wy_start = to_fx(off_x * 0.72 + 41.0);
    for y in 0..H {
        let ry = (y as f32 - H as f32 * 0.5) / 108.0;
        let sy = y as f32 * 0.62 + off_y;
        let row_wa = tables.veil_a.row(sy * 0.72);
        let row_wb = tables.veil_b.row(sy * 0.72 + 19.0);
        let mut wx_u = wx_start;
        let mut wy_u = wy_start;
        let row = y * w;
        for x in 0..w {
            let rx = (x as f32 - cx) / rx_span;
            let sx = x as f32 * 0.46 + off_x;
            let wx = (row_wa.sample_fx(wx_u) - 0.5) * 44.0;
            let wy = (row_wb.sample_fx(wy_u) - 0.5) * 24.0;
            let large = tables.veil_a.sample(sx + wx, sy * 1.25 + wy) - 0.5;
            let fine = tables
                .veil_b
                .sample(sx * 2.05 + wx * 1.35, sy * 2.6 + wy * 1.2)
                - 0.5;
            let rib = tables.pow094.sample((ry - rx * tilt).abs()) * 0.88 + rx * rx * 0.24;
            let val = rib + large * 0.56 + fine * 0.22;
            map[row + x] = val;
            v_min = v_min.min(val);
            v_max = v_max.max(val);
            wx_u = wx_u.wrapping_add(step_w);
            wy_u = wy_u.wrapping_add(step_w);
        }
    }
    let inv = 1.0 / (v_max - v_min).max(0.001);
    let (gx0, gx1, gy0, gy1) = goat::airspace_bounds(w);
    for y in 0..H {
        let row = y * w;
        let in_gy = y >= gy0 && y <= gy1;
        for x in 0..w {
            let v = &mut map[row + x];
            let torn = (*v - v_min) * inv;
            if in_gy && x >= gx0 && x <= gx1 {
                let near = goat::airspace(w, x as f32, y as f32);
                if near > 0.0 {
                    // Whatever the mood's wind is like, it takes the goat in mid-leap:
                    // neither before the take-off can be seen nor long after.
                    let with_goat = GOAT_TAKEN + (torn - GOAT_TAKEN) * 0.45;
                    *v = lerp(torn, with_goat, near);
                    continue;
                }
            }
            *v = torn;
        }
    }
    map
}

pub(super) struct CompositeInput<'a> {
    pub w: usize,
    pub color: &'a [u32],
    pub light: &'a [u32],
    pub cover: &'a [f32],
    pub rim: &'a [f32],
    pub has_rim: bool,
    pub outline: &'a Outline,
    pub light_radius: f32,
    pub veil_map: &'a [f32],
    pub pal: &'a Palette,
    pub tables: &'a SharedTables,
}

pub(super) fn composite_frame(
    input: &CompositeInput<'_>,
    exit_elapsed: Option<f32>,
    veil_p: f32,
    pixels: &mut [Color32],
) {
    if exit_elapsed.is_some() && !input.veil_map.is_empty() {
        let wind_scroll = exit_elapsed.map_or(0.0, |e| e.max(0.0) * 28.0);
        composite_exit(input, wind_scroll, veil_p, pixels);
    } else {
        composite_steady(input, pixels);
    }
}

macro_rules! cap255 {
    ($r:ident, $g:ident, $b:ident) => {
        if $r > 255 {
            $r = 255;
        }
        if $g > 255 {
            $g = 255;
        }
        if $b > 255 {
            $b = 255;
        }
    };
}

macro_rules! finish_rgb_or_mist {
    ($r:ident, $g:ident, $b:ident, $c:ident, $mist:ident, $misty:ident) => {
        if $c < 1.0 {
            let a = $misty * (1.0 - $c);
            if a > 0.004 {
                let aq = (a.min(1.0) * 256.0 + 0.5) as i32;
                $r += ((($mist & 0xFF) as i32 - $r) * aq) >> 8;
                $g += (((($mist >> 8) & 0xFF) as i32 - $g) * aq) >> 8;
                $b += (((($mist >> 16) & 0xFF) as i32 - $b) * aq) >> 8;
            }
            let cq = ($c * 256.0 + 0.5) as u32;
            Color32::from_rgba_premultiplied(
                (($r.max(0) as u32 * cq) >> 8).min(255) as u8,
                (($g.max(0) as u32 * cq) >> 8).min(255) as u8,
                (($b.max(0) as u32 * cq) >> 8).min(255) as u8,
                (255.0 * $c) as u8,
            )
        } else {
            Color32::from_rgb($r as u8, $g as u8, $b as u8)
        }
    };
}

fn composite_steady(input: &CompositeInput<'_>, pixels: &mut [Color32]) {
    let CompositeInput {
        w,
        color,
        light,
        cover,
        rim,
        has_rim,
        outline,
        light_radius,
        pal,
        ..
    } = *input;
    let is_day = !pal.is_night;
    let rim_glow_q = (if is_day { 0.46_f32 } else { 0.94_f32 } * 256.0 + 0.5) as u32;
    let spill_k = if is_day { 0.50 } else { 0.86 };
    let mist = if is_day {
        mix_rgb(pal.cloud[3], WHITE, 0.45)
    } else {
        pal.aurora_low[2]
    };
    let mist_k = if is_day { 0.62 } else { 0.40 };
    let sc_r = (pal.spark_core & 0xFF) as i32;
    let sc_g = ((pal.spark_core >> 8) & 0xFF) as i32;
    let sc_b = ((pal.spark_core >> 16) & 0xFF) as i32;
    let spill_tbl = outline.spill_table();
    let spread_tbl = outline.spread_table();
    let settled_spill = outline.spill_settled(light_radius);

    for y in 0..H {
        let row = y * w;
        // Mist belongs to the air; the water's edge keeps the water's colour.
        let misty = mist_k * smooth(HY as f32 + 2.0, HY as f32 - 10.0, y as f32);
        let crow = &color[row..row + w];
        let lrow = &light[row..row + w];
        let covrow = &cover[row..row + w];
        let rrow = &rim[row..row + w];
        let prow = &mut pixels[row..row + w];
        for x in 0..w {
            let c = covrow[x];
            let l = lrow[x];
            if c == 0.0 && l == 0 {
                prow[x] = Color32::TRANSPARENT;
                continue;
            }
            let base = crow[x];
            if c >= 1.0 && !has_rim {
                if l == 0 {
                    prow[x] = Color32::from_rgb(base as u8, (base >> 8) as u8, (base >> 16) as u8);
                } else {
                    let r = (base & 0xFF) + (((l & 0xFF) * rim_glow_q + 128) >> 8);
                    let g = ((base >> 8) & 0xFF) + ((((l >> 8) & 0xFF) * rim_glow_q + 128) >> 8);
                    let b = ((base >> 16) & 0xFF) + ((((l >> 16) & 0xFF) * rim_glow_q + 128) >> 8);
                    prow[x] = Color32::from_rgb(
                        if r > 255 { 255 } else { r as u8 },
                        if g > 255 { 255 } else { g as u8 },
                        if b > 255 { 255 } else { b as u8 },
                    );
                }
                continue;
            }
            let mut pixel = if c > 0.0 {
                let (mut r, mut g, mut b) = if l == 0 {
                    (
                        (base & 0xFF) as i32,
                        ((base >> 8) & 0xFF) as i32,
                        ((base >> 16) & 0xFF) as i32,
                    )
                } else {
                    let r = (base & 0xFF) + (((l & 0xFF) * rim_glow_q + 128) >> 8);
                    let g = ((base >> 8) & 0xFF) + ((((l >> 8) & 0xFF) * rim_glow_q + 128) >> 8);
                    let b = ((base >> 16) & 0xFF) + ((((l >> 16) & 0xFF) * rim_glow_q + 128) >> 8);
                    (
                        if r > 255 { 255 } else { r as i32 },
                        if g > 255 { 255 } else { g as i32 },
                        if b > 255 { 255 } else { b as i32 },
                    )
                };
                if has_rim && rrow[x] > 0.0 {
                    let k = rrow[x] * rrow[x];
                    let mk = (k * 0.7 * 256.0) as i32;
                    let ak = (k * 0.55 * 255.0 + 0.5) as i32;
                    r += (((sc_r - r) * mk) >> 8) + ak;
                    g += (((sc_g - g) * mk) >> 8) + ak;
                    b += (((sc_b - b) * mk) >> 8) + ak;
                    cap255!(r, g, b);
                }
                finish_rgb_or_mist!(r, g, b, c, mist, misty)
            } else {
                Color32::TRANSPARENT
            };
            // Past the edge only the scene's light reaches the desktop.
            if c < 1.0 && l != 0 {
                let sp = spill_tbl[row + x];
                if sp > 0.0 {
                    let s = if settled_spill {
                        sp
                    } else {
                        let u =
                            ((light_radius - spread_tbl[row + x]) * (1.0 / 60.0)).clamp(0.0, 1.0);
                        sp * (u * u * (3.0 - 2.0 * u))
                    };
                    let k = (1.0 - c) * s * spill_k;
                    if k > 0.01 {
                        let sr = pixel.r() as f32 + (l & 0xFF) as f32 * k;
                        let sg = pixel.g() as f32 + ((l >> 8) & 0xFF) as f32 * k;
                        let sb = pixel.b() as f32 + ((l >> 16) & 0xFF) as f32 * k;
                        pixel = Color32::from_rgba_premultiplied(
                            if sr > 255.0 { 255 } else { sr as u8 },
                            if sg > 255.0 { 255 } else { sg as u8 },
                            if sb > 255.0 { 255 } else { sb as u8 },
                            pixel.a(),
                        );
                    }
                }
            }
            prow[x] = pixel;
        }
    }
}

fn composite_exit(
    input: &CompositeInput<'_>,
    wind_scroll: f32,
    veil_p: f32,
    pixels: &mut [Color32],
) {
    let CompositeInput {
        w,
        color,
        light,
        cover,
        rim,
        has_rim,
        outline,
        light_radius,
        veil_map,
        pal,
        tables,
    } = *input;
    let is_day = !pal.is_night;
    let rim_glow_q = (if is_day { 0.46_f32 } else { 0.94_f32 } * 256.0 + 0.5) as u32;
    let spill_k = if is_day { 0.50 } else { 0.86 };
    let mist = if is_day {
        mix_rgb(pal.cloud[3], WHITE, 0.45)
    } else {
        pal.aurora_low[2]
    };
    let mist_k = if is_day { 0.62 } else { 0.40 };
    let sc_r = (pal.spark_core & 0xFF) as i32;
    let sc_g = ((pal.spark_core >> 8) & 0xFF) as i32;
    let sc_b = ((pal.spark_core >> 16) & 0xFF) as i32;
    let wake_col = if is_day {
        pal.veil_trail
    } else {
        pal.veil_edge
    };
    let wake_r = (wake_col & 0xFF) as f32;
    let wake_g = ((wake_col >> 8) & 0xFF) as f32;
    let wake_b = ((wake_col >> 16) & 0xFF) as f32;
    let wake_gain = if is_day { 0.24 } else { 0.56 };
    let fray_col = if is_day {
        pal.veil_edge
    } else {
        pal.glade_warm
    };
    let fray_r = (fray_col & 0xFF) as f32;
    let fray_g = ((fray_col >> 8) & 0xFF) as f32;
    let fray_b = ((fray_col >> 16) & 0xFF) as f32;
    let fray_gain = if is_day { 0.50 } else { 0.72 };
    let lip_edge = if is_day {
        pal.veil_trail
    } else {
        pal.glade_warm
    };
    let ve_r = (pal.veil_edge & 0xFF) as i32;
    let ve_g = ((pal.veil_edge >> 8) & 0xFF) as i32;
    let ve_b = ((pal.veil_edge >> 16) & 0xFF) as i32;
    let le_r = (lip_edge & 0xFF) as i32;
    let le_g = ((lip_edge >> 8) & 0xFF) as i32;
    let le_b = ((lip_edge >> 16) & 0xFF) as i32;
    let vt_r = (pal.veil_trail & 0xFF) as i32;
    let vt_g = ((pal.veil_trail >> 8) & 0xFF) as i32;
    let vt_b = ((pal.veil_trail >> 16) & 0xFF) as i32;
    let lip_gain = if is_day { 0.68 } else { 0.72 };
    let trail_gain = if is_day { 0.26 } else { 0.48 };
    let white_lip = if is_day {
        Color32::from_rgb(250, 252, 255)
    } else {
        Color32::WHITE
    };
    let wake_step = (0.95_f32 * 65536.0).round() as u32;
    let spill_tbl = outline.spill_table();
    let spread_tbl = outline.spread_table();
    let settled_spill = outline.spill_settled(light_radius);

    for y in 0..H {
        let row = y * w;
        // Mist belongs to the air; the water's edge keeps the water's colour.
        let misty = mist_k * smooth(HY as f32 + 2.0, HY as f32 - 10.0, y as f32);
        let wake_row =
            (veil_p > 0.0).then(|| tables.veil_b.row(y as f32 * 1.45 + wind_scroll * 0.32));
        let mut wake_u = to_fx(-wind_scroll);
        let by = (y & 3) << 2;
        let crow = &color[row..row + w];
        let lrow = &light[row..row + w];
        let covrow = &cover[row..row + w];
        let rrow = &rim[row..row + w];
        let vrow = &veil_map[row..row + w];
        let prow = &mut pixels[row..row + w];
        for x in 0..w {
            let delta = vrow[x] - veil_p;
            if delta <= -0.105 {
                prow[x] = Color32::TRANSPARENT;
                wake_u = wake_u.wrapping_add(wake_step);
                continue;
            }
            let c = covrow[x];
            let l = lrow[x];
            if c == 0.0 && l == 0 {
                prow[x] = Color32::TRANSPARENT;
                wake_u = wake_u.wrapping_add(wake_step);
                continue;
            }
            let base = crow[x];
            if c >= 1.0 && delta >= 0.125 && !has_rim {
                if l == 0 {
                    prow[x] = Color32::from_rgb(base as u8, (base >> 8) as u8, (base >> 16) as u8);
                } else {
                    let r = (base & 0xFF) + (((l & 0xFF) * rim_glow_q + 128) >> 8);
                    let g = ((base >> 8) & 0xFF) + ((((l >> 8) & 0xFF) * rim_glow_q + 128) >> 8);
                    let b = ((base >> 16) & 0xFF) + ((((l >> 16) & 0xFF) * rim_glow_q + 128) >> 8);
                    prow[x] = Color32::from_rgb(
                        if r > 255 { 255 } else { r as u8 },
                        if g > 255 { 255 } else { g as u8 },
                        if b > 255 { 255 } else { b as u8 },
                    );
                }
                wake_u = wake_u.wrapping_add(wake_step);
                continue;
            }

            let mut pixel = if c > 0.0 {
                if delta < 0.0 {
                    let shred = wake_row.as_ref().map_or(0.0, |sr| {
                        let xi = (wake_u >> 16) as usize & sr.mw;
                        let fx = (wake_u & 0xFFFF) as f32 * (1.0 / 65536.0);
                        sr.data[xi] + (sr.data[xi + 1] - sr.data[xi]) * fx
                    });
                    let wu = 1.0 + delta * (1.0 / 0.105);
                    let st = ((shred - 0.32) * 2.0).clamp(0.0, 1.0);
                    let wake = wu * wu * (st * st * (3.0 - 2.0 * st));
                    if wake <= 0.02 {
                        Color32::TRANSPARENT
                    } else {
                        let a = wake * wake_gain;
                        let a = if a > 1.0 { 1.0 } else { a };
                        let a_eff = if c < 1.0 { a * c } else { a };
                        Color32::from_rgba_premultiplied(
                            if wake_r * a_eff > 255.0 {
                                255
                            } else {
                                (wake_r * a_eff) as u8
                            },
                            if wake_g * a_eff > 255.0 {
                                255
                            } else {
                                (wake_g * a_eff) as u8
                            },
                            if wake_b * a_eff > 255.0 {
                                255
                            } else {
                                (wake_b * a_eff) as u8
                            },
                            if is_day { (a_eff * 255.0) as u8 } else { 0 },
                        )
                    }
                } else {
                    let dth = BAYER4[by | (x & 3)];
                    if delta < 0.017 {
                        let frac = delta * (1.0 / 0.017);
                        if frac < dth * 0.92 {
                            let a = frac * fray_gain;
                            let a = if a > 1.0 { 1.0 } else { a };
                            let a_eff = if c < 1.0 { a * c } else { a };
                            Color32::from_rgba_premultiplied(
                                if fray_r * a_eff > 255.0 {
                                    255
                                } else {
                                    (fray_r * a_eff) as u8
                                },
                                if fray_g * a_eff > 255.0 {
                                    255
                                } else {
                                    (fray_g * a_eff) as u8
                                },
                                if fray_b * a_eff > 255.0 {
                                    255
                                } else {
                                    (fray_b * a_eff) as u8
                                },
                                if is_day { (a_eff * 255.0) as u8 } else { 0 },
                            )
                        } else if c < 1.0 {
                            Color32::from_rgba_premultiplied(
                                (white_lip.r() as f32 * c) as u8,
                                (white_lip.g() as f32 * c) as u8,
                                (white_lip.b() as f32 * c) as u8,
                                (255.0 * c) as u8,
                            )
                        } else {
                            white_lip
                        }
                    } else {
                        let (mut r, mut g, mut b) = if l == 0 {
                            (
                                (base & 0xFF) as i32,
                                ((base >> 8) & 0xFF) as i32,
                                ((base >> 16) & 0xFF) as i32,
                            )
                        } else {
                            let r = (base & 0xFF) + (((l & 0xFF) * rim_glow_q + 128) >> 8);
                            let g = ((base >> 8) & 0xFF)
                                + ((((l >> 8) & 0xFF) * rim_glow_q + 128) >> 8);
                            let b = ((base >> 16) & 0xFF)
                                + ((((l >> 16) & 0xFF) * rim_glow_q + 128) >> 8);
                            (
                                if r > 255 { 255 } else { r as i32 },
                                if g > 255 { 255 } else { g as i32 },
                                if b > 255 { 255 } else { b as i32 },
                            )
                        };
                        if has_rim && rrow[x] > 0.0 {
                            let k = rrow[x] * rrow[x];
                            let mk = (k * 0.7 * 256.0) as i32;
                            let ak = (k * 0.55 * 255.0 + 0.5) as i32;
                            r += (((sc_r - r) * mk) >> 8) + ak;
                            g += (((sc_g - g) * mk) >> 8) + ak;
                            b += (((sc_b - b) * mk) >> 8) + ak;
                            if r > 255 {
                                r = 255;
                            }
                            if g > 255 {
                                g = 255;
                            }
                            if b > 255 {
                                b = 255;
                            }
                        }
                        if delta < 0.056 {
                            let fu = (delta - 0.017) * (1.0 / 0.039);
                            let (er, eg, eb) = if fu + (dth - 0.5) * 0.40 >= 0.45 {
                                (ve_r, ve_g, ve_b)
                            } else {
                                (le_r, le_g, le_b)
                            };
                            let k = (1.0 - fu) * lip_gain;
                            if is_day {
                                let ki = (k * 256.0) as i32;
                                r += ((er - r) * ki) >> 8;
                                g += ((eg - g) * ki) >> 8;
                                b += ((eb - b) * ki) >> 8;
                            } else {
                                let ak = (0.42 * k * 256.0 + 0.5) as i32;
                                r += (((er - r) * 141) >> 8) + ((er * ak + 128) >> 8);
                                g += (((eg - g) * 141) >> 8) + ((eg * ak + 128) >> 8);
                                b += (((eb - b) * 141) >> 8) + ((eb * ak + 128) >> 8);
                                cap255!(r, g, b);
                            }
                        } else if delta < 0.125 {
                            let fu = (delta - 0.056) * (1.0 / 0.069);
                            let rem = 1.0 - fu;
                            if rem > dth * 1.15 {
                                let ak = (rem * rem * trail_gain * 256.0 + 0.5) as i32;
                                r += (vt_r * ak + 128) >> 8;
                                g += (vt_g * ak + 128) >> 8;
                                b += (vt_b * ak + 128) >> 8;
                                cap255!(r, g, b);
                            }
                        }
                        finish_rgb_or_mist!(r, g, b, c, mist, misty)
                    }
                }
            } else {
                Color32::TRANSPARENT
            };
            // Past the edge only the scene's light reaches the desktop.
            if c < 1.0 && l != 0 && delta > -0.02 {
                let sp = spill_tbl[row + x];
                if sp > 0.0 {
                    let s = if settled_spill {
                        sp
                    } else {
                        let u =
                            ((light_radius - spread_tbl[row + x]) * (1.0 / 60.0)).clamp(0.0, 1.0);
                        sp * (u * u * (3.0 - 2.0 * u))
                    };
                    let st = ((delta + 0.02) * 10.0).clamp(0.0, 1.0);
                    let k = (1.0 - c) * s * spill_k * (st * st * (3.0 - 2.0 * st));
                    if k > 0.01 {
                        let sr = pixel.r() as f32 + (l & 0xFF) as f32 * k;
                        let sg = pixel.g() as f32 + ((l >> 8) & 0xFF) as f32 * k;
                        let sb = pixel.b() as f32 + ((l >> 16) & 0xFF) as f32 * k;
                        pixel = Color32::from_rgba_premultiplied(
                            if sr > 255.0 { 255 } else { sr as u8 },
                            if sg > 255.0 { 255 } else { sg as u8 },
                            if sb > 255.0 { 255 } else { sb as u8 },
                            pixel.a(),
                        );
                    }
                }
            }
            prow[x] = pixel;
            wake_u = wake_u.wrapping_add(wake_step);
        }
    }
}
