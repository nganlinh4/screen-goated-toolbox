//! Sculpted `SGT` chamfered pixel monogram, equatorial flare filament, readiness
//! hairline groove, and top-left pixel mood-toggle chip.

use super::canvas::{
    CHIP_SIZE, CHIP_X0, CHIP_Y0, CY, DrawCtx, HY, StarStyle, T_VEIL_DELAY, add_light, bayer,
    blend_px, draw_star4, lerp, mix_rgb, out_cubic, out_expo, out_quart, out_quint, sample_ramp,
    smooth,
};
use super::palette::{Palette, WHITE, hex};
use std::f32::consts::PI;

pub(super) struct Glyph {
    pub mask: [u8; 20 * 24],
    pub pts: Vec<(usize, usize)>,
    pub dx: i32,
    pub y0: i32,
    pub is_center: bool,
    pub start_t: f32,
    pub dur: f32,
    pub dir_x: f32,
}

impl Glyph {
    pub(super) const W: usize = 20;
    pub(super) const H: usize = 24;
}

pub(super) fn build_glyphs() -> [Glyph; 3] {
    let make = |f: fn(i32, i32) -> bool| -> ([u8; 20 * 24], Vec<(usize, usize)>) {
        let mut mask = [0u8; 20 * 24];
        let mut pts = Vec::new();
        for y in 0..Glyph::H {
            for x in 0..Glyph::W {
                if f(x as i32, y as i32) {
                    mask[y * Glyph::W + x] = 1;
                    pts.push((x, y));
                }
            }
        }
        (mask, pts)
    };
    fn rect(x: i32, y: i32, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
        x >= x0 && x <= x1 && y >= y0 && y <= y1
    }
    fn cut(x: i32, y: i32, cx: i32, cy: i32, d: i32) -> bool {
        (x - cx).abs() + (y - cy).abs() < d
    }

    let (sm, sp) = make(|x, y| {
        let hit = rect(x, y, 1, 0, 18, 3)
            || rect(x, y, 15, 2, 19, 6)
            || rect(x, y, 0, 2, 4, 11)
            || rect(x, y, 1, 10, 18, 13)
            || rect(x, y, 15, 12, 19, 21)
            || rect(x, y, 0, 17, 4, 21)
            || rect(x, y, 1, 20, 18, 23);
        hit && !(cut(x, y, 0, 0, 4)
            || cut(x, y, 19, 0, 4)
            || cut(x, y, 0, 13, 3)
            || cut(x, y, 19, 10, 3)
            || cut(x, y, 0, 23, 4)
            || cut(x, y, 19, 23, 4))
    });
    let (gm, gp) = make(|x, y| {
        let hit = rect(x, y, 1, 0, 18, 3)
            || rect(x, y, 15, 2, 19, 6)
            || rect(x, y, 0, 2, 4, 21)
            || rect(x, y, 1, 20, 18, 23)
            || rect(x, y, 15, 11, 19, 21)
            || rect(x, y, 10, 11, 19, 14);
        hit && !(cut(x, y, 0, 0, 5)
            || cut(x, y, 19, 0, 4)
            || cut(x, y, 0, 23, 5)
            || cut(x, y, 19, 23, 4)
            || (x == 10 && y == 14))
    });
    let (tm, tp) = make(|x, y| {
        let hit = rect(x, y, 0, 0, 19, 3)
            || rect(x, y, 0, 3, 2, 4)
            || rect(x, y, 17, 3, 19, 4)
            || rect(x, y, 8, 2, 11, 23);
        hit && !matches!(
            (x, y),
            (0, 0) | (19, 0) | (2, 4) | (17, 4) | (8, 23) | (11, 23)
        )
    });

    let gap = 8i32;
    let gw = Glyph::W as i32;
    let total_w = gw * 3 + gap * 2;
    let dx0 = -(total_w as f32 * 0.5).round() as i32;
    let y0 = (CY - Glyph::H as f32 * 0.5).round() as i32;
    [
        Glyph {
            mask: sm,
            pts: sp,
            dx: dx0,
            y0,
            is_center: false,
            start_t: 0.42,
            dur: 0.30,
            dir_x: -1.0,
        },
        Glyph {
            mask: gm,
            pts: gp,
            dx: dx0 + gw + gap,
            y0,
            is_center: true,
            start_t: 0.34,
            dur: 0.28,
            dir_x: 0.0,
        },
        Glyph {
            mask: tm,
            pts: tp,
            dx: dx0 + (gw + gap) * 2,
            y0,
            is_center: false,
            start_t: 0.42,
            dur: 0.30,
            dir_x: 1.0,
        },
    ]
}

const MOON_7X7: [&[u8; 7]; 7] = [
    b"0011100", b"0111000", b"1110000", b"1110000", b"1110001", b"0111110", b"0011100",
];

pub(super) fn draw_equatorial_filament(dc: &mut DrawCtx<'_>, fu: f32) {
    let (w, cx, pal) = (dc.w, dc.cx, dc.pal);
    let max_reach = (w as f32 * 0.48).max(120.0);
    let reach = if fu < 0.25 {
        out_expo(fu / 0.25) * max_reach
    } else {
        lerp(max_reach, 62.0, (fu - 0.25) / 0.53)
    }
    .max(1.0);
    let amp = if fu < 0.07 {
        fu / 0.07
    } else {
        (1.0 - ((fu - 0.07) / 0.71).clamp(0.0, 1.0)).powf(1.9)
    };
    let tint = if pal.is_night {
        pal.accent
    } else {
        pal.warm_accent
    };
    let cy_u = CY as usize;
    let x0 = (cx - reach).floor().max(0.0) as usize;
    let x1 = (cx + reach).ceil().min((w - 1) as f32) as usize;
    for x in x0..=x1 {
        let u = (x as f32 - cx).abs() / reach;
        let core_a = (1.0 - u).powf(1.05) * amp;
        let idx = cy_u * w + x;
        blend_px(dc.color, idx, WHITE, (core_a * 0.96).min(1.0));
        add_light(dc.light, idx, WHITE, core_a);
        if u < 0.88 {
            let halo_a = (1.0 - u / 0.88).powf(1.45) * amp * 0.64;
            for row_y in [cy_u - 1, cy_u + 1] {
                add_light(dc.light, row_y * w + x, tint, halo_a);
                if amp > 0.42 {
                    blend_px(dc.color, row_y * w + x, pal.corona[6], halo_a * 0.40);
                }
            }
        }
    }
}

pub(super) fn draw_word_sgt(
    dc: &mut DrawCtx<'_>,
    veil_map: &[f32],
    t: f32,
    breath_flash: f32,
    veil_p: f32,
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
    let cxi = cx.round() as i32;
    let wi = w as i32;
    let is_day = !pal.is_night;
    let sheen_x = lerp(cx - 51.0, cx + 53.0, smooth(0.76, 1.08, t));
    let sheen_active = (0.76..=1.12).contains(&t);
    let gw = Glyph::W as i32;
    let gh = Glyph::H as i32;
    let mid_y = Glyph::H as f32 * 0.5 - 0.5;

    for g in &tables.glyphs {
        let rev_u = ((t - g.start_t) / g.dur).clamp(0.0, 1.0);
        if rev_u <= 0.001 {
            continue;
        }
        let open_half_h = out_quint(rev_u) * (Glyph::H as f32 * 0.5 + 0.6);
        let settle_x = ((1.0 - out_cubic(rev_u)) * g.dir_x * -1.4).round() as i32;
        let gx0 = cxi + g.dx + settle_x;
        let gy0 = g.y0;
        let ramp = if g.is_center {
            &pal.word_g
        } else {
            &pal.word_st
        };

        if rev_u < 0.92 && veil_p < 0.0 {
            let ghost_off = ((1.0 - rev_u) * 4.0).round() as i32 + 1;
            let ga = (1.0 - rev_u) * if is_day { 0.26 } else { 0.42 };
            for ly in 0..Glyph::H {
                let d_mid = (ly as f32 - mid_y).abs();
                if d_mid < open_half_h - 0.5 || d_mid > open_half_h + 3.0 {
                    continue;
                }
                let wy = gy0
                    + ly as i32
                    + if (ly as f32) < mid_y {
                        -ghost_off
                    } else {
                        ghost_off
                    };
                if !(0..HY as i32).contains(&wy) {
                    continue;
                }
                let row = wy as usize * w;
                for lx in 0..Glyph::W {
                    if g.mask[ly * Glyph::W + lx] != 0 {
                        let wx = gx0 + lx as i32;
                        if (0..wi).contains(&wx) {
                            add_light(light, row + wx as usize, pal.accent, ga);
                        }
                    }
                }
            }
        }

        let visible = |lx: i32, ly: i32| -> bool {
            let wx = gx0 + lx;
            if lx < 0 || lx >= gw || ly < 0 || ly >= gh || !(0..wi).contains(&wx) {
                return false;
            }
            if g.mask[ly as usize * Glyph::W + lx as usize] == 0 {
                return false;
            }
            if (ly as f32 - mid_y).abs() > open_half_h {
                return false;
            }
            veil_p <= -0.08 || veil_map[(gy0 + ly) as usize * w + wx as usize] >= veil_p + 0.012
        };

        let out_a = smooth(0.0, 0.24, rev_u) * if is_day { 0.98 } else { 0.95 };
        for ly in -1..=gh + 2 {
            let wy = gy0 + ly;
            if !(0..HY as i32).contains(&wy) {
                continue;
            }
            let row = wy as usize * w;
            for lx in -1..=gw {
                let wx = gx0 + lx;
                if !(0..wi).contains(&wx) || visible(lx, ly) {
                    continue;
                }
                let adj = visible(lx - 1, ly)
                    || visible(lx + 1, ly)
                    || visible(lx, ly - 1)
                    || visible(lx, ly + 1);
                let idx = row + wx as usize;
                if adj {
                    blend_px(color, idx, pal.word_outline, out_a);
                    light[idx] = 0;
                } else if visible(lx - 1, ly - 1)
                    || visible(lx + 1, ly - 1)
                    || visible(lx - 1, ly + 1)
                    || visible(lx + 1, ly + 1)
                {
                    blend_px(
                        color,
                        idx,
                        pal.word_outline,
                        out_a * if is_day { 0.72 } else { 0.56 },
                    );
                } else if visible(lx, ly - 2) || visible(lx, ly - 3) {
                    blend_px(
                        color,
                        idx,
                        pal.word_outline,
                        out_a * if is_day { 0.30 } else { 0.36 },
                    );
                }
            }
        }

        let upper = [ramp[1], ramp[2], ramp[3]];
        let lower = [ramp[0], ramp[1], ramp[2]];
        let waist_gleam = mix_rgb(ramp[2], WHITE, 0.38);
        let bot_tint = mix_rgb(ramp[0], pal.word_rim, 0.48);
        for ly in 0..Glyph::H {
            let wy = gy0 + ly as i32;
            if !(0..HY as i32).contains(&wy) {
                continue;
            }
            let row = wy as usize * w;
            let dist_mid = (ly as f32 - mid_y).abs();
            let cool_age = if rev_u >= 0.999 {
                ((t - (g.start_t + g.dur)) / 0.16).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let seam_hot = if rev_u < 0.999 {
                smooth(4.2, 0.0, open_half_h - dist_mid)
            } else {
                (1.0 - cool_age) * smooth(5.5, 0.0, Glyph::H as f32 * 0.5 - dist_mid)
            };
            let v = ly as f32 / (Glyph::H - 1) as f32;
            for lx in 0..Glyph::W {
                if !visible(lx as i32, ly as i32) {
                    continue;
                }
                let wx = (gx0 + lx as i32) as usize;
                let idx = row + wx;
                let top_edge = ly == 0 || g.mask[(ly - 1) * Glyph::W + lx] == 0;
                let bot_edge = ly + 1 == Glyph::H || g.mask[(ly + 1) * Glyph::W + lx] == 0;
                let d = (bayer(wx, wy as usize) - 0.5) * 0.16;
                let mut col = if top_edge {
                    WHITE
                } else if bot_edge {
                    bot_tint
                } else if v < 0.44 {
                    sample_ramp(&upper, 1.0 - v * 1.62, d)
                } else if ly == 11 {
                    ramp[0]
                } else if ly == 12 {
                    waist_gleam
                } else {
                    sample_ramp(&lower, 0.14 + ((v - 0.50) / 0.50) * 0.58, d)
                };
                let sheen = if sheen_active {
                    let sd = (wx as f32 - sheen_x) + (ly as f32 - Glyph::H as f32 * 0.5) * 0.55;
                    if sd.abs() < 2.2 {
                        1.0
                    } else if (sd + 3.0).abs() < 1.3 {
                        0.48
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                let mut exit_hot = breath_flash * if top_edge || bot_edge { 0.95 } else { 0.32 };
                if veil_p > -0.10 {
                    exit_hot = exit_hot.max(smooth(0.12, 0.0, veil_map[idx] - (veil_p + 0.012)));
                }
                let hot = seam_hot.max(sheen).max(exit_hot).clamp(0.0, 1.0);
                if hot > 0.62 {
                    col = WHITE;
                } else if hot > 0.22 {
                    col = mix_rgb(col, pal.word_rim, (hot - 0.22) * 1.8);
                }
                color[idx] = col;
                light[idx] = 0;
                if hot > 0.15 {
                    let hc = if hot > 0.68 { WHITE } else { pal.word_rim };
                    add_light(light, idx, hc, hot * if is_day { 0.52 } else { 0.90 });
                } else if top_edge && pal.is_night {
                    add_light(light, idx, WHITE, 0.22);
                }
            }
        }
    }

    if (0.99..=1.54).contains(&t) && veil_p < 0.0 {
        let u = (t - 0.99) / 0.55;
        let env = (u * PI).sin() * (1.0 - u * 0.35);
        let tg = &tables.glyphs[2];
        draw_star4(
            color,
            light,
            w,
            (cxi + tg.dx + gw - 2) as f32,
            (tg.y0 + 1) as f32,
            StarStyle {
                arm: 6.4 * env,
                col: pal.accent,
                core_col: WHITE,
                alpha: env,
                light_k: 0.96,
            },
        );
    }
}

pub(super) fn draw_theme_chip(color: &mut [u32], w: usize, pal: &Palette, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let fill = if pal.is_night {
        hex(0x091322)
    } else {
        hex(0x112945)
    };
    let border = mix_rgb(pal.accent, WHITE, 0.42);
    for y in 0..CHIP_SIZE {
        for x in 0..CHIP_SIZE {
            let edge_x = x == 0 || x + 1 == CHIP_SIZE;
            let edge_y = y == 0 || y + 1 == CHIP_SIZE;
            if edge_x && edge_y {
                continue;
            }
            let edge = edge_x || edge_y;
            blend_px(
                color,
                (CHIP_Y0 + y) * w + (CHIP_X0 + x),
                if edge { border } else { fill },
                alpha * if edge { 0.48 } else { 0.44 },
            );
        }
    }
    let icx = (CHIP_X0 + 6) as i32;
    let icy = (CHIP_Y0 + 6) as i32;
    if pal.is_night {
        for dy in -1..=1 {
            for dx in -1..=1 {
                blend_px(
                    color,
                    (icy + dy) as usize * w + (icx + dx) as usize,
                    WHITE,
                    alpha * 0.92,
                );
            }
        }
        for (dx, dy) in [
            (0, -3),
            (0, 3),
            (-3, 0),
            (3, 0),
            (-2, -2),
            (2, -2),
            (-2, 2),
            (2, 2),
        ] {
            blend_px(
                color,
                (icy + dy) as usize * w + (icx + dx) as usize,
                pal.accent,
                alpha * 0.85,
            );
        }
    } else {
        for (gy, row) in MOON_7X7.iter().enumerate() {
            for (gx, &ch) in row.iter().enumerate() {
                if ch == b'1' {
                    blend_px(
                        color,
                        (CHIP_Y0 + 3 + gy) * w + (CHIP_X0 + 3 + gx),
                        WHITE,
                        alpha * 0.94,
                    );
                }
            }
        }
    }
}

pub(super) fn draw_readiness_hairline(
    dc: &mut DrawCtx<'_>,
    t: f32,
    exit_elapsed: Option<f32>,
    leave: f32,
) {
    let a = smooth(0.66, 1.06, t) * leave;
    if a <= 0.01 {
        return;
    }
    let (w, pal) = (dc.w, dc.pal);
    let cxi = dc.cx.round() as i32;
    let max_half = 50i32.min(cxi - 2);
    let load_u = out_quart(((t - 0.48) / 0.66).clamp(0.0, 1.0));
    let retract = exit_elapsed.map_or(1.0, |e| 1.0 - smooth(0.0, T_VEIL_DELAY + 0.03, e) * 0.36);
    let half_w = (max_half as f32 * load_u * retract).round() as i32;
    let bar_y = 158usize;
    for x in (cxi - max_half)..=(cxi + max_half) {
        let fade = smooth(
            max_half as f32,
            (max_half - 12) as f32,
            (x - cxi).abs() as f32,
        );
        blend_px(
            dc.color,
            bar_y * w + x as usize,
            pal.sub_dim,
            a * 0.30 * fade,
        );
    }
    let settle_glow = 1.0 - smooth(1.06, 1.38, t);
    for x in (cxi - half_w)..=(cxi + half_w) {
        let dist = (x - cxi).abs() as f32;
        let fade = smooth(max_half as f32, (max_half - 16) as f32, dist);
        let tip_hot = smooth((half_w - 6).max(0) as f32, half_w.max(1) as f32, dist) * settle_glow;
        let col = if tip_hot > 0.45 { WHITE } else { pal.accent };
        let line_a = a * (0.48 + 0.46 * settle_glow) * (0.35 + 0.65 * fade);
        let idx = bar_y * w + x as usize;
        blend_px(dc.color, idx, col, (line_a + tip_hot * 0.5).min(1.0));
        add_light(dc.light, idx, col, line_a * 0.50 + tip_hot * 0.85);
    }
    let jewel_a = a * (0.78 + 0.22 * (t * 2.8).sin());
    blend_px(dc.color, bar_y * w + cxi as usize, WHITE, jewel_a);
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        blend_px(
            dc.color,
            (bar_y as i32 + dy) as usize * w + (cxi + dx) as usize,
            pal.accent,
            jewel_a * 0.72,
        );
    }
}
