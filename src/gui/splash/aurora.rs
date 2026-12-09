//! Three-curtain folded night aurora adapted from `pixelfx/src/fx/weather/aurora.js` (MIT).

use super::canvas::{BASE_W, BAYER4, DrawCtx, HY, add_light, blend_px, box_blur_sky, smooth};
use super::palette::AuroraStyle;
use std::f32::consts::TAU;

pub(super) struct AuroraScratch {
    pub intensity: Vec<f32>,
    pub height_v: Vec<f32>,
    pub bloom: Vec<f32>,
    pub blur_tmp: Vec<f32>,
    pub rays: Vec<PeakRay>,
}

pub(super) struct PeakRay {
    x: i32,
    hem: i32,
    h: f32,
    k: f32,
}

impl AuroraScratch {
    pub(super) fn new(w: usize) -> Self {
        let sky_n = w * HY;
        Self {
            intensity: vec![0.0; sky_n],
            height_v: vec![0.0; sky_n],
            bloom: vec![0.0; sky_n],
            blur_tmp: vec![0.0; sky_n],
            rays: Vec::with_capacity(96),
        }
    }

    pub(super) fn ensure_width(&mut self, w: usize) {
        let sky_n = w * HY;
        if self.intensity.len() != sky_n {
            self.intensity.resize(sky_n, 0.0);
            self.height_v.resize(sky_n, 0.0);
            self.bloom.resize(sky_n, 0.0);
            self.blur_tmp.resize(sky_n, 0.0);
        }
    }
}

struct CurtainSpec {
    y: f32,
    slope: f32,
    amp: f32,
    lam: f32,
    fold: f32,
    flam: f32,
    height: f32,
    k: f32,
    s0: f32,
    s1: f32,
    rip: f32,
    c: [f32; 3],
    hue: f32,
    s_mul: f32,
}

fn curtains_for(style: AuroraStyle) -> [CurtainSpec; 3] {
    match style {
        AuroraStyle::Ribbon => [
            CurtainSpec {
                y: 31.0,
                slope: -0.07,
                amp: 7.0,
                lam: 170.0,
                fold: 18.0,
                flam: 118.0,
                height: 34.0,
                k: 0.92,
                s0: -165.0,
                s1: 165.0,
                rip: 1.5,
                c: [1.0, 1.0, 2.0],
                hue: 0.32,
                s_mul: 4.2,
            },
            CurtainSpec {
                y: 63.0,
                slope: 0.14,
                amp: 10.0,
                lam: 198.0,
                fold: 22.0,
                flam: 128.0,
                height: 62.0,
                k: 1.72,
                s0: -160.0,
                s1: 155.0,
                rip: 2.2,
                c: [1.0, 2.0, 3.0],
                hue: 0.02,
                s_mul: 3.9,
            },
            CurtainSpec {
                y: 86.0,
                slope: -0.06,
                amp: 4.5,
                lam: 132.0,
                fold: 12.0,
                flam: 92.0,
                height: 22.0,
                k: 0.56,
                s0: -165.0,
                s1: 165.0,
                rip: 1.3,
                c: [2.0, 1.0, 3.0],
                hue: 0.06,
                s_mul: 4.5,
            },
        ],
        AuroraStyle::Crimson => [
            CurtainSpec {
                y: 38.0,
                slope: 0.07,
                amp: 6.5,
                lam: 180.0,
                fold: 15.0,
                flam: 128.0,
                height: 36.0,
                k: 0.80,
                s0: -165.0,
                s1: 165.0,
                rip: 1.5,
                c: [1.0, 1.0, 2.0],
                hue: 0.36,
                s_mul: 3.6,
            },
            CurtainSpec {
                y: 72.0,
                slope: -0.12,
                amp: 9.5,
                lam: 205.0,
                fold: 20.0,
                flam: 134.0,
                height: 58.0,
                k: 1.58,
                s0: -160.0,
                s1: 158.0,
                rip: 2.1,
                c: [1.0, 2.0, 3.0],
                hue: 0.03,
                s_mul: 3.8,
            },
            CurtainSpec {
                y: 90.0,
                slope: 0.04,
                amp: 4.0,
                lam: 135.0,
                fold: 11.0,
                flam: 95.0,
                height: 22.0,
                k: 0.54,
                s0: -165.0,
                s1: 165.0,
                rip: 1.2,
                c: [2.0, 1.0, 3.0],
                hue: 0.02,
                s_mul: 4.4,
            },
        ],
        AuroraStyle::Nebula => [
            CurtainSpec {
                y: 34.0,
                slope: 0.17,
                amp: 8.5,
                lam: 185.0,
                fold: 19.0,
                flam: 132.0,
                height: 42.0,
                k: 1.00,
                s0: -165.0,
                s1: 165.0,
                rip: 1.7,
                c: [1.0, 1.0, 2.0],
                hue: 0.34,
                s_mul: 3.2,
            },
            CurtainSpec {
                y: 66.0,
                slope: 0.15,
                amp: 11.0,
                lam: 210.0,
                fold: 22.0,
                flam: 138.0,
                height: 64.0,
                k: 1.64,
                s0: -160.0,
                s1: 158.0,
                rip: 2.2,
                c: [1.0, 2.0, 3.0],
                hue: 0.04,
                s_mul: 3.4,
            },
            CurtainSpec {
                y: 88.0,
                slope: 0.07,
                amp: 4.5,
                lam: 140.0,
                fold: 12.0,
                flam: 98.0,
                height: 22.0,
                k: 0.52,
                s0: -165.0,
                s1: 165.0,
                rip: 1.2,
                c: [2.0, 1.0, 3.0],
                hue: 0.02,
                s_mul: 4.0,
            },
        ],
        AuroraStyle::Pillars => [
            CurtainSpec {
                y: 36.0,
                slope: -0.05,
                amp: 5.0,
                lam: 175.0,
                fold: 8.0,
                flam: 112.0,
                height: 42.0,
                k: 0.94,
                s0: -165.0,
                s1: 165.0,
                rip: 1.0,
                c: [1.0, 1.0, 2.0],
                hue: 0.28,
                s_mul: 7.2,
            },
            CurtainSpec {
                y: 70.0,
                slope: 0.10,
                amp: 8.5,
                lam: 205.0,
                fold: 10.0,
                flam: 118.0,
                height: 70.0,
                k: 1.74,
                s0: -160.0,
                s1: 158.0,
                rip: 1.3,
                c: [1.0, 2.0, 3.0],
                hue: 0.02,
                s_mul: 7.8,
            },
            CurtainSpec {
                y: 89.0,
                slope: -0.03,
                amp: 4.0,
                lam: 135.0,
                fold: 7.0,
                flam: 88.0,
                height: 24.0,
                k: 0.54,
                s0: -165.0,
                s1: 165.0,
                rip: 0.9,
                c: [2.0, 1.0, 3.0],
                hue: 0.04,
                s_mul: 8.2,
            },
        ],
        AuroraStyle::Boreal => [
            CurtainSpec {
                y: 31.0,
                slope: -0.07,
                amp: 7.0,
                lam: 175.0,
                fold: 14.0,
                flam: 122.0,
                height: 36.0,
                k: 0.90,
                s0: -165.0,
                s1: 165.0,
                rip: 1.5,
                c: [1.0, 1.0, 2.0],
                hue: 0.34,
                s_mul: 5.2,
            },
            CurtainSpec {
                y: 62.0,
                slope: 0.14,
                amp: 10.0,
                lam: 202.0,
                fold: 18.0,
                flam: 130.0,
                height: 64.0,
                k: 1.78,
                s0: -160.0,
                s1: 155.0,
                rip: 2.1,
                c: [1.0, 2.0, 3.0],
                hue: 0.02,
                s_mul: 5.0,
            },
            CurtainSpec {
                y: 86.0,
                slope: -0.04,
                amp: 4.0,
                lam: 128.0,
                fold: 10.0,
                flam: 92.0,
                height: 22.0,
                k: 0.54,
                s0: -165.0,
                s1: 165.0,
                rip: 1.2,
                c: [2.0, 1.0, 3.0],
                hue: 0.02,
                s_mul: 5.4,
            },
        ],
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
    scratch.ensure_width(w);
    scratch.intensity.fill(0.0);
    scratch.height_v.fill(0.0);
    scratch.rays.clear();

    let period = 10.0_f32;
    let cyc = |c: f32, ph: f32| TAU * c * t / period + ph;
    let breath = (0.82 + 0.18 * cyc(1.0, -0.9).sin()) * vis;
    let fast = 256.0 * 1.8 * t / period;
    let slow = 256.0 * 0.9 * t / period;
    let span = w as f32 * 0.5 + 42.0;
    let slope_scale = (BASE_W as f32 / w as f32).min(1.0);
    let curtains = curtains_for(pal.aurora_style);

    for (n_idx, c) in curtains.iter().enumerate() {
        let n = n_idx as f32;
        let s0 = c.s0.min(-span);
        let s1 = c.s1.max(span);
        let mut p1 = 0.0_f32;
        let mut p2 = 0.0_f32;
        let mut last_x = -999.0_f32;
        let mut s = s0;
        while s < s1 {
            let x = cx
                + s
                + c.fold * (TAU * s / c.flam + cyc(c.c[0], n * 2.1 + pal.seed as f32 * 0.1)).sin()
                + 4.5 * (TAU * s / 52.0 + cyc(c.c[2], n)).sin();
            if x >= -2.0 && x < (w + 1) as f32 {
                let hem = c.y
                    + c.slope * s * slope_scale
                    + c.amp * (TAU * s / c.lam + cyc(c.c[1], n * 1.7)).sin()
                    + c.rip * (TAU * s / 21.0 - cyc(6.0, n)).sin();
                let env = smooth(s0, s0 + 42.0, s) * (1.0 - smooth(s1 - 46.0, s1, s));
                let r1 = ((field.sample(
                    s * c.s_mul - fast + n * 40.0 + u_off,
                    10.0 + n * 30.0 + v_off,
                ) - 0.36)
                    * 3.3)
                    .clamp(0.0, 1.0);
                let r2 = ((field.sample(
                    s * (c.s_mul * 0.86) + fast * 0.72 + n * 90.0 + u_off,
                    50.0 + n * 13.0 + v_off,
                ) - 0.34)
                    * 3.1)
                    .clamp(0.0, 1.0);
                let patch =
                    field.sample(s * 0.75 + slow + n * 17.0 + u_off, 80.0 + n * 9.0 + v_off);
                let center_ease = 0.58 + 0.42 * smooth(16.0, 62.0, (x - cx).abs());
                let k = c.k
                    * env
                    * breath
                    * center_ease
                    * (0.22 + 0.78 * r1)
                    * (0.38 + 1.38 * (patch - 0.24).max(0.0));
                if k >= 0.01 {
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
                        let inv = 1.0 / h.max(1.0);
                        let k0 = k * 0.5 * (1.0 - fr);
                        let k1 = k * 0.5 * fr;
                        let mut v = (hem - 0.5 - top as f32) * inv;
                        for yi in top..=bot {
                            let pr = if v >= 0.0 {
                                tables.aur_prof[((v * 200.0) as usize).min(200)]
                            } else {
                                (0.48 + v * h * 0.16).max(0.0)
                            };
                            if pr > 0.0 {
                                let hv = (v + c.hue).clamp(0.0, 1.0);
                                if xi >= 0 {
                                    let o = yi * w + xi as usize;
                                    scratch.intensity[o] += k0 * pr;
                                    scratch.height_v[o] += k0 * pr * hv;
                                }
                                if xi + 1 < w as i32 {
                                    let o1 = yi * w + (xi + 1) as usize;
                                    scratch.intensity[o1] += k1 * pr;
                                    scratch.height_v[o1] += k1 * pr * hv;
                                }
                            }
                            v -= inv;
                        }
                    }
                }
            }
            s += 0.5;
        }
    }

    // Separate soft bloom over unblurred 7-step posterized curtains keeps folds sharp.
    box_blur_sky(
        w,
        &scratch.intensity,
        &mut scratch.blur_tmp,
        &mut scratch.bloom,
        4,
    );

    let low = &pal.aurora_low;
    let up = &pal.aurora_up;
    for y in 0..HY.saturating_sub(2) {
        let row = y * w;
        let by = (y & 3) << 2;
        let h_fade = smooth((HY - 1) as f32, (HY - 14) as f32, y as f32);
        for xi in 0..w {
            let i = row + xi;
            let raw_full = scratch.intensity[i];
            let raw = raw_full * h_fade;
            let bl = scratch.bloom[i] * h_fade;
            let mut lk = if bl > 0.015 {
                (bl * 0.56).min(0.38)
            } else {
                0.0
            };
            let mut l_col = low[4];
            if raw >= 0.03 {
                let e = (raw * 1.48) / (1.0 + raw * 1.48);
                let v = scratch.height_v[i] / (raw_full + 1e-6);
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
                if v > 0.36 {
                    lv = lv.min(5);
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
                    if lv < 5 {
                        blend_px(color, i, col, a * 0.86);
                    } else if a >= 1.0 || a > bay {
                        blend_px(color, i, col, 0.94);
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
                add_light(light, i, l_col, lk);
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
