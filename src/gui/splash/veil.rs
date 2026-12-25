//! Domain-warped fluid wind-parted exit veil and premultiplied RGBA compositing.

use super::canvas::{
    BASE_W, BAYER4, H, HY, SharedTables, T_VEIL_DELAY, T_VEIL_SPAN, add_rgb, lerp, mix_rgb, over,
    smooth,
};
use super::goat;
use super::outline::Outline;
use super::palette::{Palette, WHITE};
use eframe::egui::Color32;

pub(super) fn veil_progress(exit_elapsed: Option<f32>) -> f32 {
    match exit_elapsed {
        Some(e) if e >= T_VEIL_DELAY => {
            // Gathers speed and keeps it, so the last of the scene is flung off screen.
            let u = (e - T_VEIL_DELAY) / T_VEIL_SPAN;
            let parted = if u < 0.5 { 2.0 * u * u } else { 2.0 * u - 0.5 };
            lerp(0.05, 1.12, parted.min(1.0))
        }
        _ => -0.22,
    }
}

/// Progress of the veil at which it reaches the leaping goat.
const GOAT_TAKEN: f32 = 0.24;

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
        let ry = (y as f32 - H as f32 * 0.5) / 108.0;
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
    for (idx, v) in map.iter_mut().enumerate() {
        let torn = (*v - v_min) * inv;
        // Whatever the mood's wind is like, it takes the goat in mid-leap: neither
        // before the take-off can be seen nor long after.
        let with_goat = GOAT_TAKEN + (torn - GOAT_TAKEN) * 0.45;
        let near = goat::airspace(w, (idx % w) as f32, (idx / w) as f32);
        *v = lerp(torn, with_goat, near);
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
    pub cover: &'a [f32],
    pub rim: &'a [f32],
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
    let CompositeInput {
        w,
        color,
        light,
        cover,
        rim,
        outline,
        light_radius,
        veil_map,
        pal,
        tables,
    } = *input;
    let is_day = !pal.is_night;
    let in_exit_veil = exit_elapsed.is_some_and(|e| e >= T_VEIL_DELAY);
    let rim_glow_k = if is_day { 0.46 } else { 0.94 };
    let wind_scroll = exit_elapsed.map_or(0.0, |e| (e - T_VEIL_DELAY).max(0.0) * 28.0);
    let spill_k = if is_day { 0.50 } else { 0.86 };
    let shade = |x: usize, y: usize, idx: usize| -> Color32 {
        let mut out = add_rgb(color[idx], light[idx], rim_glow_k);
        if rim[idx] > 0.0 {
            let k = rim[idx] * rim[idx];
            out = add_rgb(mix_rgb(out, pal.spark_core, k * 0.7), WHITE, k * 0.55);
        }
        if in_exit_veil {
            let delta = veil_map[idx] - veil_p;
            let dth = BAYER4[(y & 3) << 2 | (x & 3)];
            if delta < 0.0 {
                return cleared_wake_pixel(pal, tables, x as f32, y as f32, delta, wind_scroll);
            }
            if delta < 0.017 {
                let frac = delta / 0.017;
                if frac < dth * 0.92 {
                    let ec = if is_day {
                        pal.veil_edge
                    } else {
                        pal.glade_warm
                    };
                    return overlay_pixel(ec, frac * if is_day { 0.50 } else { 0.72 }, is_day);
                }
                return if is_day {
                    Color32::from_rgb(250, 252, 255)
                } else {
                    Color32::WHITE
                };
            }
            if delta < 0.056 {
                let fu = (delta - 0.017) / 0.039;
                let ec = if fu + (dth - 0.5) * 0.40 >= 0.45 {
                    pal.veil_edge
                } else if is_day {
                    pal.veil_trail
                } else {
                    pal.glade_warm
                };
                let k = (1.0 - fu) * if is_day { 0.68 } else { 0.72 };
                out = if is_day {
                    mix_rgb(out, ec, k)
                } else {
                    add_rgb(mix_rgb(out, ec, 0.55), ec, 0.42 * k)
                };
            } else if delta < 0.125 {
                let fu = (delta - 0.056) / 0.069;
                if 1.0 - fu > dth * 1.15 {
                    let k = (1.0 - fu) * (1.0 - fu) * if is_day { 0.26 } else { 0.48 };
                    out = add_rgb(out, pal.veil_trail, k);
                }
            }
        }
        let [r, g, b, _] = out.to_le_bytes();
        Color32::from_rgb(r, g, b)
    };
    let mist = if is_day {
        mix_rgb(pal.cloud[3], WHITE, 0.45)
    } else {
        pal.aurora_low[2]
    };
    let mist_k = if is_day { 0.62 } else { 0.40 };
    for y in 0..H {
        // Mist belongs to the air; the water's edge keeps the water's colour.
        let misty = mist_k * smooth(HY as f32 + 2.0, HY as f32 - 10.0, y as f32);
        for x in 0..w {
            let idx = y * w + x;
            let c = cover[idx];
            if c >= 1.0 {
                pixels[idx] = shade(x, y, idx);
                continue;
            }
            let mut out = if c > 0.0 {
                over(shade(x, y, idx), mist, misty * (1.0 - c)).gamma_multiply(c)
            } else {
                Color32::TRANSPARENT
            };
            // Past the edge only the scene's light reaches the desktop.
            let k = (1.0 - c) * outline.spill(idx, light_radius) * spill_k;
            if light[idx] != 0 && k > 0.01 && (!in_exit_veil || veil_map[idx] > veil_p) {
                let [r, g, b, _] = light[idx].to_le_bytes();
                let add = |dst: u8, src: u8| (dst as f32 + src as f32 * k).min(255.0) as u8;
                out = Color32::from_rgba_premultiplied(
                    add(out.r(), r),
                    add(out.g(), g),
                    add(out.b(), b),
                    out.a(),
                );
            }
            pixels[idx] = out;
        }
    }
}
