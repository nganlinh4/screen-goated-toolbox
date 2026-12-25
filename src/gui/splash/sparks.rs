//! 120 Hz fixed-step curl-wind spark, ember ribbon, and water-crest star pool.

use super::canvas::{
    BASE_W, BEAD_BASE, CY, H, HY, R_DISC, Rng, SharedTables, T_ALIGN, WATER_H, out_quint,
};
use super::palette::{Palette, WHITE};
use super::veil::veil_progress;
use super::wordmark::Glyph;
use eframe::egui::Color32;
use std::f32::consts::PI;

const DT_FIXED: f32 = 1.0 / 120.0;
const MAX_SPARKS: usize = 360;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SparkKind {
    Dot,
    Ribbon,
    Star,
    WaterStar,
}

struct Spark {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: f32,
    life: f32,
    col: u32,
    kind: SparkKind,
    drag: f32,
    wind_k: f32,
    grav: f32,
}

pub(super) struct SparkPool {
    sim_t: f32,
    prev_veil_p: f32,
    rng: Rng,
    ignited: bool,
    seam_acc: f32,
    veil_acc: f32,
    glint_acc: f32,
    sparks: Vec<Spark>,
    glyph_shed: [[u8; Glyph::W * Glyph::H]; 3],
}

impl SparkPool {
    pub(super) fn new(seed: u32, skip_intro_burst: bool) -> Self {
        Self {
            sim_t: 0.0,
            prev_veil_p: -0.2,
            rng: Rng::new(seed * 19 + 7),
            ignited: skip_intro_burst,
            seam_acc: 0.0,
            veil_acc: 0.0,
            glint_acc: 0.0,
            sparks: Vec::with_capacity(MAX_SPARKS),
            glyph_shed: [[0; Glyph::W * Glyph::H]; 3],
        }
    }

    pub(super) fn shift_x(&mut self, delta_x: f32) {
        for s in &mut self.sparks {
            s.x += delta_x;
        }
    }

    pub(super) fn advance(
        &mut self,
        w: usize,
        t: f32,
        exit_elapsed: Option<f32>,
        pal: &Palette,
        tables: &SharedTables,
        veil_map: &[f32],
    ) {
        if self.sim_t == 0.0 && self.ignited && t > T_ALIGN {
            self.sim_t = t;
            return;
        }
        let rem = (t - self.sim_t).clamp(0.0, 0.12);
        if rem <= 1e-6 {
            self.sim_t = t;
            return;
        }
        let steps = (rem / DT_FIXED - 1e-6).ceil().max(1.0) as usize;
        let dt = rem / steps as f32;
        for step_idx in 0..steps {
            let sub_exit = exit_elapsed.map(|e| (e - rem + dt * (step_idx + 1) as f32).max(0.0));
            self.step_fixed(w, dt, sub_exit, pal, tables, veil_map);
        }
        self.sim_t = t;
    }

    fn push(&mut self, cap: usize, spark: Spark) {
        if self.sparks.len() < cap {
            self.sparks.push(spark);
        }
    }

    fn emit_ignition_burst(&mut self, cx: f32, cap: usize, pal: &Palette) {
        let is_day = !pal.is_night;
        for i in 0..48 {
            let spread = (self.rng.next_f32() + self.rng.next_f32() - 1.0) * 0.56;
            let ang = if i % 2 == 0 { spread } else { PI + spread };
            let spd = self.rng.range(48.0, 178.0) * (1.0 - spread.abs() * 0.45);
            let start_r = if is_day {
                self.rng.range(8.0, 18.0)
            } else {
                R_DISC + self.rng.range(1.2, 6.0)
            };
            let col = if i % 3 == 0 {
                WHITE
            } else if i % 2 == 0 {
                pal.accent
            } else {
                pal.corona[5]
            };
            let kind = if i % 5 == 0 {
                SparkKind::Star
            } else if i % 2 == 0 {
                SparkKind::Ribbon
            } else {
                SparkKind::Dot
            };
            let (life, drag) = (self.rng.range(0.38, 0.88), self.rng.range(1.9, 3.3));
            self.push(
                cap,
                Spark {
                    x: cx + ang.cos() * start_r,
                    y: CY + ang.sin() * start_r * if is_day { 0.65 } else { 0.92 },
                    vx: ang.cos() * spd,
                    vy: ang.sin() * spd * 0.58,
                    age: 0.0,
                    life,
                    col,
                    kind,
                    drag,
                    wind_k: 1.05,
                    grav: -5.0,
                },
            );
        }
        let (ox, oy) = if is_day {
            (cx, CY)
        } else {
            (cx + BEAD_BASE.cos() * R_DISC, CY + BEAD_BASE.sin() * R_DISC)
        };
        let offset = if is_day { 0.0 } else { 1.8 };
        for i in 0..20 {
            let ang = if is_day {
                self.rng.range(-PI, 0.0)
            } else {
                BEAD_BASE + self.rng.range(-0.92, 0.92)
            };
            let spd = self.rng.range(26.0, 84.0);
            let life = self.rng.range(0.32, 0.74);
            self.push(
                cap,
                Spark {
                    x: ox + ang.cos() * offset,
                    y: oy + ang.sin() * offset,
                    vx: ang.cos() * spd,
                    vy: ang.sin() * spd,
                    age: 0.0,
                    life,
                    col: if i % 2 == 0 { WHITE } else { pal.warm_accent },
                    kind: if i % 3 == 0 {
                        SparkKind::Star
                    } else {
                        SparkKind::Ribbon
                    },
                    drag: 2.6,
                    wind_k: 0.9,
                    grav: -4.0,
                },
            );
        }
    }

    fn emit_veil_embers(
        &mut self,
        w: usize,
        dt: f32,
        vp: f32,
        pal: &Palette,
        tables: &SharedTables,
        veil_map: &[f32],
    ) {
        let cx = w as f32 * 0.5;
        let cxi = cx.round() as i32;
        let cap = spark_cap(w);
        for (gi, g) in tables.glyphs.iter().enumerate() {
            for &(lx, ly) in g.pts.iter().step_by(3) {
                let li = ly * Glyph::W + lx;
                if self.glyph_shed[gi][li] != 0 {
                    continue;
                }
                let wx_i = cxi + g.dx + lx as i32;
                if !(0..w as i32).contains(&wx_i) {
                    continue;
                }
                let (wx, wy) = (wx_i as usize, (g.y0 + ly as i32) as usize);
                if veil_map[wy * w + wx] <= vp {
                    self.glyph_shed[gi][li] = 1;
                    if self.rng.next_f32() < 0.44 {
                        let spd = self.rng.range(24.0, 78.0);
                        let ang = -0.24
                            + self.rng.range(-0.62, 0.48)
                            + if (wx as f32) < cx { -0.35 } else { 0.08 };
                        let col = pick_three(
                            &mut self.rng,
                            0.36,
                            0.74,
                            pal.spark_core,
                            pal.spark_tail,
                            pal.veil_trail,
                        );
                        let kind = pick_kind(&mut self.rng, 0.22, 0.67);
                        let (life, drag) = (self.rng.range(0.24, 0.48), self.rng.range(1.6, 2.8));
                        self.push(
                            cap,
                            Spark {
                                x: wx as f32,
                                y: wy as f32,
                                vx: ang.cos() * spd,
                                vy: ang.sin() * spd,
                                age: 0.0,
                                life,
                                col,
                                kind,
                                drag,
                                wind_k: 1.75,
                                grav: -8.0,
                            },
                        );
                    }
                }
            }
        }
        if vp >= 0.90 {
            return;
        }
        let life_scale = 1.0 - (vp - 0.55).clamp(0.0, 0.35) * 1.45;
        self.veil_acc += dt * 165.0 * (w as f32 / BASE_W as f32);
        while self.veil_acc >= 1.0 {
            self.veil_acc -= 1.0;
            for _ in 0..6 {
                let (x, y) = (
                    self.rng.int_inclusive(2, w - 3),
                    self.rng.int_inclusive(2, H - 3),
                );
                let mv = veil_map[y * w + x];
                if mv >= self.prev_veil_p - 0.02 && mv <= vp + 0.04 {
                    let vy = if (y as f32) < CY {
                        self.rng.range(-36.0, -6.0)
                    } else {
                        self.rng.range(4.0, 34.0)
                    };
                    let vx = self.rng.range(18.0, 66.0);
                    let col = pick_three(
                        &mut self.rng,
                        0.42,
                        0.78,
                        pal.spark_core,
                        pal.veil_edge,
                        pal.veil_trail,
                    );
                    let kind = pick_kind(&mut self.rng, 0.20, 0.64);
                    let life = self.rng.range(0.18, 0.34) * life_scale;
                    self.push(
                        cap,
                        Spark {
                            x: x as f32,
                            y: y as f32,
                            vx,
                            vy,
                            age: 0.0,
                            life,
                            col,
                            kind,
                            drag: 2.1,
                            wind_k: 1.65,
                            grav: -4.0,
                        },
                    );
                    break;
                }
            }
        }
    }

    fn step_fixed(
        &mut self,
        w: usize,
        dt: f32,
        exit_elapsed: Option<f32>,
        pal: &Palette,
        tables: &SharedTables,
        veil_map: &[f32],
    ) {
        let cx = w as f32 * 0.5;
        let cxi = cx.round() as i32;
        let cap = spark_cap(w);
        self.sim_t += dt;
        let t = self.sim_t;
        if !self.ignited && t >= T_ALIGN {
            self.ignited = true;
            self.emit_ignition_burst(cx, cap, pal);
        }
        if (0.34..=0.74).contains(&t) {
            self.seam_acc += dt * 112.0;
            while self.seam_acc >= 1.0 {
                self.seam_acc -= 1.0;
                let g = &tables.glyphs[self.rng.int_inclusive(0, 2)];
                let u = (t - g.start_t) / g.dur;
                if !(0.04..0.95).contains(&u) {
                    continue;
                }
                let sgn = if self.rng.next_f32() < 0.5 { -1.0 } else { 1.0 };
                let lx = self.rng.int_inclusive(0, Glyph::W - 1);
                let ly = ((Glyph::H as f32 * 0.5 + sgn * out_quint(u) * (Glyph::H as f32 * 0.5))
                    .round() as i32)
                    .clamp(0, (Glyph::H - 1) as i32) as usize;
                if g.mask[ly * Glyph::W + lx] == 0 {
                    continue;
                }
                let vx = self.rng.range(-6.0, 14.0) + g.dir_x * 6.0;
                let vy = sgn * self.rng.range(10.0, 28.0) - 4.0;
                let life = self.rng.range(0.24, 0.54);
                let col = if self.rng.next_f32() < 0.52 {
                    WHITE
                } else {
                    pal.accent
                };
                self.push(
                    cap,
                    Spark {
                        x: (cxi + g.dx + lx as i32) as f32,
                        y: (g.y0 + ly as i32) as f32,
                        vx,
                        vy,
                        age: 0.0,
                        life,
                        col,
                        kind: SparkKind::Dot,
                        drag: 3.1,
                        wind_k: 1.1,
                        grav: -6.0,
                    },
                );
            }
        }
        if t >= 0.52 && exit_elapsed.is_none() {
            self.glint_acc += dt * 5.2;
            while self.glint_acc >= 1.0 {
                self.glint_acc -= 1.0;
                let ry = self.rng.next_f32().powf(1.45) * 34.0;
                let half = 4.0 + (ry / WATER_H as f32) * 20.0;
                let gx = cx + (self.rng.next_f32() + self.rng.next_f32() - 1.0) * half;
                let (vx, life) = (self.rng.range(-1.5, 1.5), self.rng.range(0.22, 0.42));
                self.push(
                    cap,
                    Spark {
                        x: gx,
                        y: HY as f32 + 2.0 + ry,
                        vx,
                        vy: 0.6,
                        age: 0.0,
                        life,
                        col: WHITE,
                        kind: SparkKind::WaterStar,
                        drag: 4.0,
                        wind_k: 0.0,
                        grav: 0.0,
                    },
                );
            }
        }
        let vp = veil_progress(exit_elapsed);
        if vp > 0.0 && vp < 1.14 {
            self.emit_veil_embers(w, dt, vp, pal, tables, veil_map);
        }
        self.prev_veil_p = vp;

        let mut i = 0;
        while i < self.sparks.len() {
            let s = &mut self.sparks[i];
            s.age += dt;
            if s.age >= s.life {
                self.sparks.swap_remove(i);
                continue;
            }
            if s.wind_k > 0.0 {
                let a = (s.y * 0.052 + t * 2.1 + s.x * 0.018).sin() * 1.4
                    + (s.x * 0.041 - t * 1.7).cos() * 0.9;
                s.vx += (26.0 + a.cos() * 20.0) * s.wind_k * dt;
                s.vy += (-13.0 + a.sin() * 17.0) * s.wind_k * dt;
            }
            let damp = (-s.drag * dt).exp();
            s.vx *= damp;
            s.vy = s.vy * damp + s.grav * dt;
            s.x += s.vx * dt;
            s.y += s.vy * dt;
            i += 1;
        }
    }

    pub(super) fn draw(
        &self,
        w: usize,
        pixels: &mut [Color32],
        pal: &Palette,
        veil_map: &[f32],
        in_exit_veil: bool,
        veil_p: f32,
    ) {
        let is_day = !pal.is_night;
        let wi = w as i32;
        for s in &self.sparks {
            let u = s.age / s.life;
            let xi = s.x.round() as i32;
            let yi = s.y.round() as i32;
            let cleared = in_exit_veil
                && (0..wi).contains(&xi)
                && (0..H as i32).contains(&yi)
                && veil_map[yi as usize * w + xi as usize] < veil_p;
            if s.kind == SparkKind::WaterStar {
                if cleared {
                    continue;
                }
                let env = (u * PI).sin();
                plot_pixel(pixels, w, is_day, (xi, yi), WHITE, env * 0.95, 0.85);
                if env > 0.45 {
                    let ka = (env - 0.45) * 1.35;
                    plot_pixel(pixels, w, is_day, (xi - 1, yi), pal.glade_warm, ka, 0.6);
                    plot_pixel(pixels, w, is_day, (xi + 1, yi), pal.glade_warm, ka, 0.6);
                    plot_pixel(
                        pixels,
                        w,
                        is_day,
                        (xi, yi - 1),
                        pal.glade_soft,
                        ka * 0.72,
                        0.5,
                    );
                    plot_pixel(
                        pixels,
                        w,
                        is_day,
                        (xi, yi + 1),
                        pal.glade_soft,
                        ka * 0.72,
                        0.5,
                    );
                }
                continue;
            }
            let a = (1.0 - u).powf(1.35);
            let over_light = is_day && cleared;
            let head_col = if over_light { pal.veil_edge } else { WHITE };
            let col = if over_light {
                if u < 0.28 {
                    pal.veil_edge
                } else {
                    pal.spark_tail
                }
            } else if u < 0.28 {
                WHITE
            } else {
                s.col
            };
            match s.kind {
                SparkKind::Star => {
                    let arm = ((1.0 - u) * 3.5).max(1.0);
                    plot_pixel(pixels, w, is_day, (xi, yi), head_col, a, 0.82);
                    for k in 1..=arm.ceil() as i32 {
                        let ka = a * (1.0 - k as f32 / (arm + 0.3)).max(0.0);
                        plot_pixel(pixels, w, is_day, (xi - k, yi), col, ka, 0.55);
                        plot_pixel(pixels, w, is_day, (xi + k, yi), col, ka, 0.55);
                        plot_pixel(pixels, w, is_day, (xi, yi - k), col, ka, 0.55);
                        plot_pixel(pixels, w, is_day, (xi, yi + k), col, ka, 0.55);
                    }
                }
                SparkKind::Ribbon => {
                    let spd = s.vx.hypot(s.vy);
                    let (dx, dy) = if spd > 1.0 {
                        (-s.vx / spd, -s.vy / spd)
                    } else {
                        (0.0, 0.0)
                    };
                    let steps = (spd * 0.056).clamp(1.5, 6.8).ceil() as i32;
                    let denom = (steps + 1) as f32;
                    for k in 0..=steps {
                        let kf = k as f32 / denom;
                        let pos = (
                            (s.x + dx * k as f32).round() as i32,
                            (s.y + dy * k as f32).round() as i32,
                        );
                        plot_pixel(
                            pixels,
                            w,
                            is_day,
                            pos,
                            if k == 0 { head_col } else { col },
                            a * (1.0 - kf).powf(1.4),
                            0.56,
                        );
                    }
                }
                SparkKind::Dot => plot_pixel(pixels, w, is_day, (xi, yi), col, a, 0.62),
                SparkKind::WaterStar => {}
            }
        }
    }
}

fn spark_cap(w: usize) -> usize {
    (MAX_SPARKS * w / BASE_W).max(MAX_SPARKS)
}

fn pick_three(rng: &mut Rng, t1: f32, t2: f32, a: u32, b: u32, c: u32) -> u32 {
    let v = rng.next_f32();
    if v < t1 {
        a
    } else if v < t2 {
        b
    } else {
        c
    }
}

fn pick_kind(rng: &mut Rng, t_star: f32, t_ribbon: f32) -> SparkKind {
    let v = rng.next_f32();
    if v < t_star {
        SparkKind::Star
    } else if v < t_ribbon {
        SparkKind::Ribbon
    } else {
        SparkKind::Dot
    }
}

pub(super) fn plot_pixel(
    pixels: &mut [Color32],
    w: usize,
    is_day: bool,
    (px, py): (i32, i32),
    col: u32,
    a: f32,
    add_k: f32,
) {
    if !(0..w as i32).contains(&px) || !(0..H as i32).contains(&py) || a <= 0.01 {
        return;
    }
    let idx = py as usize * w + px as usize;
    let (sr, sg, sb) = (
        (col & 0xFF) as f32,
        ((col >> 8) & 0xFF) as f32,
        ((col >> 16) & 0xFF) as f32,
    );
    let dst = pixels[idx];
    if dst.a() == 255 {
        pixels[idx] = Color32::from_rgb(
            (dst.r() as f32 + (sr - dst.r() as f32) * a + sr * a * add_k).min(255.0) as u8,
            (dst.g() as f32 + (sg - dst.g() as f32) * a + sg * a * add_k).min(255.0) as u8,
            (dst.b() as f32 + (sb - dst.b() as f32) * a + sb * a * add_k).min(255.0) as u8,
        );
    } else if is_day {
        let inv = 1.0 - a;
        let da = dst.a() as f32 / 255.0;
        pixels[idx] = Color32::from_rgba_premultiplied(
            (sr * a + dst.r() as f32 * inv).min(255.0) as u8,
            (sg * a + dst.g() as f32 * inv).min(255.0) as u8,
            (sb * a + dst.b() as f32 * inv).min(255.0) as u8,
            ((a + da * inv) * 255.0).min(255.0) as u8,
        );
    } else {
        let gain = a * (0.85 + add_k * 0.45);
        pixels[idx] = Color32::from_rgba_premultiplied(
            (dst.r() as f32 + sr * gain).min(255.0) as u8,
            (dst.g() as f32 + sg * gain).min(255.0) as u8,
            (dst.b() as f32 + sb * gain).min(255.0) as u8,
            dst.a(),
        );
    }
}
