//! Domain-warped fluid wind-parted exit veil and premultiplied RGBA compositing.

use super::canvas::{
    BASE_W, BAYER4, CY, H, SharedTables, T_VEIL_DELAY, T_VEIL_SPAN, add_rgb, in_out_quad, lerp,
    mix_rgb, smooth,
};
use super::palette::Palette;
use eframe::egui::Color32;

pub(super) fn veil_progress(exit_elapsed: Option<f32>) -> f32 {
    match exit_elapsed {
        Some(e) if e >= T_VEIL_DELAY => {
            lerp(0.05, 1.12, in_out_quad((e - T_VEIL_DELAY) / T_VEIL_SPAN))
        }
        _ => -0.22,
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
    for y in 0..H {
        let ry = (y as f32 - (CY + 7.0)) / 78.0;
        let row = y * w;
        for x in 0..w {
            let rx = (x as f32 - cx) / rx_span;
            let sx = x as f32 * 0.46 + off_x;
            let sy = y as f32 * 0.62 + off_y;
            let wx = (tables.veil_a.sample(sx * 0.72, sy * 0.72) - 0.5) * 44.0;
            let wy = (tables.veil_b.sample(sx * 0.72 + 41.0, sy * 0.72 + 19.0) - 0.5) * 24.0;
            let large = tables.veil_a.sample(sx + wx, sy * 1.25 + wy) - 0.5;
            let fine = tables
                .veil_b
                .sample(sx * 2.05 + wx * 1.35, sy * 2.6 + wy * 1.2)
                - 0.5;
            let rib = (ry - rx * tilt).abs().powf(0.94) * 0.88 + rx * rx * 0.24;
            let val = rib + large * 0.56 + fine * 0.22;
            map[row + x] = val;
            v_min = v_min.min(val);
            v_max = v_max.max(val);
        }
    }
    let inv = 1.0 / (v_max - v_min).max(0.001);
    for v in &mut map {
        *v = (*v - v_min) * inv;
    }
    map
}

fn overlay_pixel(col: u32, alpha: f32, is_day: bool) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    let r = ((col & 0xFF) as f32 * a).min(255.0) as u8;
    let g = (((col >> 8) & 0xFF) as f32 * a).min(255.0) as u8;
    let b = (((col >> 16) & 0xFF) as f32 * a).min(255.0) as u8;
    Color32::from_rgba_premultiplied(r, g, b, if is_day { (a * 255.0) as u8 } else { 0 })
}

fn cleared_wake_pixel(
    pal: &Palette,
    tables: &SharedTables,
    x: f32,
    y: f32,
    delta: f32,
    scroll: f32,
) -> Color32 {
    if delta <= -0.105 {
        return Color32::TRANSPARENT;
    }
    let wu = 1.0 + delta / 0.105;
    let shred = tables
        .veil_b
        .sample(x * 0.95 - scroll, y * 1.45 + scroll * 0.32);
    let wake = wu * wu * smooth(0.32, 0.82, shred);
    if wake <= 0.02 {
        return Color32::TRANSPARENT;
    }
    let is_day = !pal.is_night;
    let col = if is_day {
        pal.veil_trail
    } else {
        pal.veil_edge
    };
    overlay_pixel(col, wake * if is_day { 0.24 } else { 0.56 }, is_day)
}

pub(super) struct CompositeInput<'a> {
    pub w: usize,
    pub color: &'a [u32],
    pub light: &'a [u32],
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
    let CompositeInput {
        w,
        color,
        light,
        veil_map,
        pal,
        tables,
    } = *input;
    let is_day = !pal.is_night;
    let in_exit_veil = exit_elapsed.is_some_and(|e| e >= T_VEIL_DELAY);
    let rim_glow_k = if is_day { 0.46 } else { 0.94 };
    let wind_scroll = exit_elapsed.map_or(0.0, |e| (e - T_VEIL_DELAY).max(0.0) * 28.0);
    for y in 0..H {
        let row = y * w;
        let by = (y & 3) << 2;
        let yf = y as f32;
        for x in 0..w {
            let idx = row + x;
            let lit = add_rgb(color[idx], light[idx], rim_glow_k);
            let mut out = lit;
            if in_exit_veil {
                let delta = veil_map[idx] - veil_p;
                let dth = BAYER4[by | (x & 3)];
                if delta < 0.0 {
                    pixels[idx] = cleared_wake_pixel(pal, tables, x as f32, yf, delta, wind_scroll);
                    continue;
                }
                if delta < 0.017 {
                    let frac = delta / 0.017;
                    if frac < dth * 0.92 {
                        let ec = if is_day {
                            pal.veil_edge
                        } else {
                            pal.glade_warm
                        };
                        let tm = frac * if is_day { 0.50 } else { 0.72 };
                        pixels[idx] = overlay_pixel(ec, tm, is_day);
                        continue;
                    }
                    pixels[idx] = if is_day {
                        Color32::from_rgb(250, 252, 255)
                    } else {
                        Color32::WHITE
                    };
                    continue;
                }
                if delta < 0.056 {
                    let fu = (delta - 0.017) / 0.039;
                    let ec = if fu + (dth - 0.5) * 0.40 < 0.45 {
                        if is_day {
                            pal.veil_trail
                        } else {
                            pal.glade_warm
                        }
                    } else {
                        pal.veil_edge
                    };
                    let k = (1.0 - fu) * if is_day { 0.68 } else { 0.72 };
                    out = if is_day {
                        mix_rgb(lit, ec, k)
                    } else {
                        add_rgb(mix_rgb(lit, ec, 0.55), ec, 0.42 * k)
                    };
                } else if delta < 0.125 {
                    let fu = (delta - 0.056) / 0.069;
                    if 1.0 - fu > dth * 1.15 {
                        let k = (1.0 - fu) * (1.0 - fu) * if is_day { 0.26 } else { 0.48 };
                        out = add_rgb(lit, pal.veil_trail, k);
                    }
                }
            }
            pixels[idx] = Color32::from_rgb(
                (out & 0xFF) as u8,
                ((out >> 8) & 0xFF) as u8,
                ((out >> 16) & 0xFF) as u8,
            );
        }
    }
}
