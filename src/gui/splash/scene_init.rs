//! Procedural seeding helpers for static and ambient splash scenery layers.

use super::canvas::{
    BASE_W, CY, HY, R_DISC, Rng, SKY_LIFT, bayer, blend_px, blend_ramp, lerp, mix_rgb, shared,
    smooth,
};
use super::eclipse::Plume;
use super::goat;
use super::outline::Outline;
use super::palette::{AuroraStyle, Palette, WHITE, hex};
use super::scene::Stage;
use super::sky_day::{Cirrus, CloudLobe};
use super::stage_cache::SkyPolar;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

pub(super) struct Layers {
    pub sky_polar: Arc<SkyPolar>,
    pub sky: Vec<u32>,
    pub stars: Vec<Star>,
    pub motes: Vec<AmbientMote>,
    pub plumes: Vec<Plume>,
    pub cirrus: Vec<Cirrus>,
    pub cloud_back: Vec<CloudLobe>,
    pub cloud_front: Vec<CloudLobe>,
    pub birds: Vec<Bird>,
    pub ridge_far: Vec<usize>,
    pub ridge_near: Vec<usize>,
    pub crag: Vec<usize>,
    pub in_wisps: Vec<InWisp>,
    pub outline: Outline,
}

pub(super) fn build_layers(pal: &Palette, stage: Stage, sky_polar: Arc<SkyPolar>) -> Layers {
    let w = stage.w;
    let cx = w as f32 * 0.5;
    let mut rng = Rng::new(pal.seed);
    let mut sky = vec![0u32; w * HY];
    for y in 0..HY {
        let warped = (y as f32 / (HY - 1) as f32).powf(1.12);
        let row = y * w;
        // Dither only where bands meet; repeat the 4 Bayer columns across the row.
        let cols = [
            blend_ramp(
                &pal.sky,
                (warped * 20.0 + (bayer(0, y) - 0.5) * 0.52).floor() / 20.0,
            ),
            blend_ramp(
                &pal.sky,
                (warped * 20.0 + (bayer(1, y) - 0.5) * 0.52).floor() / 20.0,
            ),
            blend_ramp(
                &pal.sky,
                (warped * 20.0 + (bayer(2, y) - 0.5) * 0.52).floor() / 20.0,
            ),
            blend_ramp(
                &pal.sky,
                (warped * 20.0 + (bayer(3, y) - 0.5) * 0.52).floor() / 20.0,
            ),
        ];
        for (x, slot) in sky[row..row + w].iter_mut().enumerate() {
            *slot = cols[x & 3];
        }
    }
    let (stars, motes, plumes) = if pal.is_night {
        (
            build_stars(w, pal, &mut rng, &mut sky),
            build_night_motes(w, pal, &mut rng),
            build_plumes(&mut rng),
        )
    } else {
        (Vec::new(), build_day_motes(w, pal, &mut rng), Vec::new())
    };
    let (cirrus, cloud_back, cloud_front, birds) = if pal.is_night {
        (Vec::new(), Vec::new(), Vec::new(), Vec::new())
    } else {
        build_day_scenery(w, pal, &mut rng)
    };
    let (ridge_far, ridge_near) = build_ridges(w, &mut rng);
    let wisp_max = (cx - 21.0).max(60.0);
    let in_wisps = (0..24)
        .map(|i| InWisp {
            x0: cx + if i % 2 == 0 { 1.0 } else { -1.0 } * rng.range(28.0, wisp_max),
            y0: CY + rng.range(-36.0, 36.0),
            ctrl_y: CY + rng.range(-24.0, 24.0),
            delay: rng.range(0.0, 0.11),
            tail: rng.range(0.14, 0.26),
        })
        .collect();
    Layers {
        sky_polar,
        sky,
        stars,
        motes,
        plumes,
        cirrus,
        cloud_back,
        cloud_front,
        birds,
        ridge_far,
        ridge_near,
        crag: goat::build_crag(w, pal.seed),
        in_wisps,
        outline: Outline::new(w, stage.window_half, pal, shared()),
    }
}

pub(super) struct Star {
    pub x: usize,
    pub y: usize,
    pub tier: u8,
    pub base: u32,
    pub phase: f32,
    pub speed: f32,
    pub bright: f32,
}

pub(super) struct AmbientMote {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub phase: f32,
    pub bright: f32,
    pub wide: bool,
}

pub(super) struct Bird {
    pub x0: f32,
    pub y0: f32,
    pub vx: f32,
    pub phase: f32,
    pub amp: f32,
}

pub(super) struct InWisp {
    pub x0: f32,
    pub y0: f32,
    pub ctrl_y: f32,
    pub delay: f32,
    pub tail: f32,
}

fn scaled_count(base: usize, w: usize) -> usize {
    (base as f32 * (w as f32 / BASE_W as f32))
        .round()
        .max(base as f32 * 0.6) as usize
}

pub(super) fn build_stars(w: usize, pal: &Palette, rng: &mut Rng, sky: &mut [u32]) -> Vec<Star> {
    let cx = w as f32 * 0.5;
    let is_nebula = pal.aurora_style == AuroraStyle::Nebula;
    let warm_gold = hex(0xfde68a);
    let mut stars = Vec::new();
    for _ in 0..scaled_count(if is_nebula { 168 } else { 132 }, w) {
        let (x, y) = (rng.int_inclusive(1, w - 2), rng.int_inclusive(2, HY - 10));
        if (x as f32 - cx).hypot(y as f32 - CY) < R_DISC + 3.0 {
            continue;
        }
        let tr = rng.next_f32();
        let tier = if tr < if is_nebula { 0.14 } else { 0.09 } {
            2
        } else if tr < 0.34 {
            1
        } else {
            0
        };
        let warm = rng.next_f32();
        let base = if warm < 0.26 {
            mix_rgb(WHITE, pal.accent, 0.55)
        } else if warm < 0.42 {
            mix_rgb(WHITE, warm_gold, 0.40)
        } else {
            mix_rgb(WHITE, pal.aurora_up[5], 0.36)
        };
        stars.push(Star {
            x,
            y,
            tier,
            base,
            phase: rng.range(0.0, TAU),
            speed: rng.range(1.6, 4.4),
            bright: rng.range(0.38, 0.98) * smooth((HY - 6) as f32, HY as f32 * 0.34, y as f32),
        });
    }
    for _ in 0..scaled_count(if is_nebula { 260 } else { 145 }, w) {
        let along = rng.next_f32();
        let spread = (rng.next_f32() + rng.next_f32() - 1.0) * 28.0;
        let x = (along * (w as f32 + 20.0) - 10.0 + spread * 0.42).round() as i32;
        let y = (along * (82 + SKY_LIFT) as f32 + 2.0 - spread * 0.72).round() as i32;
        if (0..w as i32).contains(&x)
            && (0..(HY - 14) as i32).contains(&y)
            && (x as f32 - cx).hypot(y as f32 - CY) >= R_DISC + 14.0
        {
            let fade = (1.0 - spread.abs() / 28.0) * smooth((HY - 12) as f32, 34.0, y as f32);
            blend_px(
                sky,
                y as usize * w + x as usize,
                pal.milky_or_cirrus,
                fade * rng.range(0.11, 0.28),
            );
        }
    }
    stars
}

pub(super) fn build_night_motes(w: usize, pal: &Palette, rng: &mut Rng) -> Vec<AmbientMote> {
    let base = if pal.embers {
        26
    } else if pal.snow_motes {
        28
    } else {
        14
    };
    (0..scaled_count(base, w))
        .map(|_| AmbientMote {
            x: rng.range(0.0, w as f32),
            y: rng.range(10.0, (HY - 3) as f32),
            vx: if pal.snow_motes {
                rng.range(3.5, 8.5)
            } else {
                rng.range(1.8, 5.2)
            },
            vy: if pal.embers {
                rng.range(-12.0, -5.0)
            } else if pal.snow_motes {
                rng.range(2.2, 5.8)
            } else {
                rng.range(-4.2, -1.4)
            },
            phase: rng.range(0.0, TAU),
            bright: rng.range(0.38, 0.88),
            wide: false,
        })
        .collect()
}

pub(super) fn build_day_motes(w: usize, pal: &Palette, rng: &mut Rng) -> Vec<AmbientMote> {
    let base = if pal.petals { 28 } else { 22 };
    (0..scaled_count(base, w))
        .map(|i| AmbientMote {
            x: rng.range(0.0, w as f32),
            y: rng.range(8.0, (HY - 8) as f32),
            vx: if pal.petals {
                rng.range(7.0, 13.5)
            } else {
                rng.range(2.8, 7.2)
            },
            vy: if pal.petals {
                rng.range(3.2, 7.2)
            } else {
                rng.range(-3.6, -0.8)
            },
            phase: rng.range(0.0, TAU),
            bright: rng.range(0.42, 0.88),
            wide: pal.petals && i % 2 == 0,
        })
        .collect()
}

pub(super) fn build_plumes(rng: &mut Rng) -> Vec<Plume> {
    (0..36)
        .map(|i| {
            let is_eq = i < 28;
            let spread = if is_eq {
                (rng.next_f32() + rng.next_f32() - 1.0) * 0.62
            } else {
                (rng.next_f32() - 0.5) * 0.9
            };
            let a = if is_eq {
                if i % 2 == 0 { spread } else { PI + spread }
            } else if i % 4 == 1 {
                -PI * 0.5 + spread
            } else {
                PI * 0.5 + spread
            };
            let eq_w = a.cos().abs();
            Plume {
                a,
                len: if is_eq {
                    lerp(20.0, 66.0, eq_w.powf(1.45)) * rng.range(0.72, 1.24)
                } else {
                    rng.range(7.0, 15.0)
                },
                bend: if is_eq {
                    -a.sin() * a.cos() * rng.range(0.00045, 0.00095)
                } else {
                    rng.range(-0.00035, 0.00035)
                },
                wave: rng.range(0.015, 0.032),
                phase: rng.range(0.0, TAU),
                speed: rng.range(0.95, 1.95),
                bright: if is_eq {
                    rng.range(0.48, 1.0)
                } else {
                    rng.range(0.24, 0.50)
                },
                thick: if is_eq && eq_w > 0.78 {
                    rng.range(1.2, 2.2)
                } else {
                    0.9
                },
            }
        })
        .collect()
}

pub(super) fn build_day_scenery(
    w: usize,
    pal: &Palette,
    rng: &mut Rng,
) -> (Vec<Cirrus>, Vec<CloudLobe>, Vec<CloudLobe>, Vec<Bird>) {
    let cx = w as f32 * 0.5;
    let ratio = w as f32 / BASE_W as f32;
    let max_dist = cx + 7.0;
    let make_bank =
        |rng: &mut Rng, base_y: f32, base_count: usize, min_r: f32, max_r: f32, push: f32| {
            let count = (scaled_count(base_count, w) + 1) & !1;
            let denom = (count / 2).saturating_sub(1).max(1) as f32;
            let spd_k = if push > 55.0 { 1.0 } else { 0.62 };
            (0..count)
                .map(|i| {
                    let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                    let t_pos = (i / 2) as f32 / denom;
                    let dist = push + t_pos * (max_dist - push).max(12.0) + rng.range(-8.0, 8.0);
                    CloudLobe {
                        cx: cx + side * dist,
                        base_y: base_y + rng.range(-2.0, 3.0),
                        rx: rng.range(min_r, max_r) * 1.52,
                        ry: rng.range(min_r * 0.68, max_r * 1.04)
                            * (0.64 + t_pos.powf(1.05) * 0.74)
                            * pal.cloud_density,
                        speed: rng.range(0.95, 1.75) * spd_k,
                        bump_a: rng.range(0.0, TAU),
                        bump_b: rng.range(0.0, TAU),
                    }
                })
                .collect()
        };
    let shift = cx - BASE_W as f32 * 0.5;
    let mut cirrus = vec![
        Cirrus {
            x: 42.0 + shift,
            y: 17.0,
            len: 68.0,
            arc: 5.5,
            tilt: -0.10,
            speed: 1.3,
        },
        Cirrus {
            x: 66.0 + shift,
            y: 27.0,
            len: 46.0,
            arc: 3.5,
            tilt: -0.07,
            speed: 1.0,
        },
        Cirrus {
            x: 24.0 + shift,
            y: 39.0,
            len: 44.0,
            arc: 2.8,
            tilt: -0.04,
            speed: 0.9,
        },
        Cirrus {
            x: 192.0 + shift,
            y: 16.0,
            len: 74.0,
            arc: 6.0,
            tilt: 0.09,
            speed: 1.35,
        },
        Cirrus {
            x: 212.0 + shift,
            y: 26.0,
            len: 50.0,
            arc: 3.6,
            tilt: 0.06,
            speed: 1.05,
        },
        Cirrus {
            x: 226.0 + shift,
            y: 38.0,
            len: 42.0,
            arc: 2.5,
            tilt: 0.04,
            speed: 0.92,
        },
        Cirrus {
            x: 128.0 + shift,
            y: 12.0,
            len: 60.0,
            arc: 4.0,
            tilt: -0.02,
            speed: 1.15,
        },
    ];
    let wing_extra = ((shift / 58.0).floor().max(0.0)) as usize;
    for k in 0..wing_extra {
        let offset = 136.0 + k as f32 * 64.0;
        for side in [-1.0_f32, 1.0] {
            cirrus.push(Cirrus {
                x: cx + side * offset + rng.range(-10.0, 10.0),
                y: rng.range(15.0, 38.0),
                len: rng.range(46.0, 74.0),
                arc: rng.range(2.8, 5.6),
                tilt: side * rng.range(0.04, 0.09),
                speed: rng.range(0.92, 1.32),
            });
        }
    }
    for (i, c) in cirrus.iter_mut().enumerate() {
        c.y += SKY_LIFT as f32 * if i % 3 == 0 { 0.35 } else { 0.95 };
    }
    let back = make_bank(rng, (HY - 12) as f32, 12, 11.0, 21.0, 44.0);
    let front = make_bank(rng, (HY - 3) as f32, 10, 9.0, 17.0, 60.0);
    let lift = SKY_LIFT as f32;
    let birds = vec![
        Bird {
            x0: 32.0 * ratio,
            y0: 45.0 + lift,
            vx: 6.8,
            phase: 0.2,
            amp: 1.3,
        },
        Bird {
            x0: 44.0 * ratio,
            y0: 51.0 + lift,
            vx: 6.1,
            phase: 2.0,
            amp: 1.0,
        },
        Bird {
            x0: 25.0 * ratio,
            y0: 54.0 + lift,
            vx: 6.4,
            phase: 4.1,
            amp: 1.2,
        },
        Bird {
            x0: 196.0 * ratio,
            y0: 40.0 + lift,
            vx: -4.2,
            phase: 1.1,
            amp: 0.9,
        },
    ];
    (cirrus, back, front, birds)
}

pub(super) fn build_ridges(w: usize, rng: &mut Rng) -> (Vec<usize>, Vec<usize>) {
    let (mut far, mut near) = (vec![HY; w], vec![HY; w]);
    let cx = w as f32 * 0.5;
    let base_cx = BASE_W as f32 * 0.5;
    let (s1, s2, s3) = (
        rng.range(0.0, TAU),
        rng.range(0.0, TAU),
        rng.range(0.0, TAU),
    );
    for x in 0..w {
        let xf = x as f32 - cx + base_cx;
        let nx = (x as f32 - cx).abs() / cx;
        let fh = smooth(0.22, 0.95, nx)
            * 14.2
            * (0.56
                + 0.26 * (xf * 0.048 + s1).sin()
                + 0.14 * (xf * 0.115 + s2).sin()
                + 0.08 * (xf * 0.21 + s3).cos());
        let nh = smooth(0.34, 0.99, nx)
            * 10.6
            * (0.52
                + 0.28 * (xf * 0.072 + s2 + 1.3).sin()
                + 0.18 * (xf * 0.17 + s1).cos()
                + 0.07 * (xf * 0.34 + s3).sin());
        far[x] = HY.saturating_sub(fh.max(0.0).round() as usize);
        near[x] = HY.saturating_sub(nh.max(0.0).round() as usize);
    }
    (far, near)
}
