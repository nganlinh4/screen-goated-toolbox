//! Small moving things in the air. They belong to the scene but are not held by its
//! edge, so each one is described as plain cells that either side can draw.

use super::canvas::{BEAD_BASE, CY, HY, R_DISC, T_ALIGN, hash2, in_cubic, out_quad, smooth};
use super::palette::{Palette, WHITE, hex};
use super::scene_init::{AmbientMote, Bird, InWisp};
use std::f32::consts::PI;

/// One lit cell: position, colour, opacity, and emitted light.
pub(super) struct Speck {
    pub x: i32,
    pub y: i32,
    pub col: u32,
    pub a: f32,
    pub glow: f32,
}

pub(super) struct Air<'a> {
    pub w: usize,
    pub pal: &'a Palette,
    pub motes: &'a [AmbientMote],
    pub birds: &'a [Bird],
}

impl Air<'_> {
    pub(super) fn draw(&self, t: f32, vis: f32, plot: &mut impl FnMut(Speck)) {
        if self.pal.is_night {
            self.night_motes(t, vis, plot);
            self.shooting_star(t, plot);
        } else {
            self.birds(t, vis, plot);
            self.day_motes(t, vis, plot);
        }
    }

    fn night_motes(&self, t: f32, vis: f32, plot: &mut impl FnMut(Speck)) {
        let span_y = (HY - 12) as f32;
        for m in self.motes {
            let x = (m.x + t * m.vx + (t * 2.0 + m.phase).sin() * 4.5).rem_euclid(self.w as f32);
            let y = (m.y + t * m.vy).rem_euclid(span_y) + 4.0;
            let a =
                m.bright * (0.55 + 0.45 * (t * 4.1 + m.phase).sin()) * smooth(8.0, 32.0, y) * vis;
            let col = if self.pal.embers {
                self.pal.corona[if a > 0.6 { 5 } else { 4 }]
            } else if self.pal.snow_motes {
                WHITE
            } else {
                self.pal.accent
            };
            plot(Speck {
                x: x as i32,
                y: y as i32,
                col,
                a,
                glow: a * 0.65,
            });
        }
    }

    fn day_motes(&self, t: f32, vis: f32, plot: &mut impl FnMut(Speck)) {
        let col = if self.pal.petals {
            hex(0xffeaf3)
        } else {
            WHITE
        };
        let span_y = (HY - 10) as f32;
        for m in self.motes {
            let x = (m.x + t * m.vx + (t * 2.0 + m.phase).sin() * 4.2).rem_euclid(self.w as f32);
            let y = (m.y + t * m.vy + (t * 1.4 + m.phase).cos() * 2.2).rem_euclid(span_y) + 4.0;
            let a = m.bright * (0.45 + 0.42 * (t * 2.9 + m.phase).sin()) * vis;
            let (x, y) = (x as i32, y as i32);
            let glow = 0.0;
            plot(Speck { x, y, col, a, glow });
            if m.wide {
                plot(Speck {
                    x: x + 1,
                    y,
                    col: self.pal.accent,
                    a: a * 0.78,
                    glow,
                });
            }
        }
    }

    fn shooting_star(&self, t: f32, plot: &mut impl FnMut(Speck)) {
        if t < 1.46 {
            return;
        }
        let since = t - 1.46;
        let u = since.rem_euclid(6.5) / 0.62;
        if u >= 1.0 {
            return;
        }
        let nth = (since / 6.5) as i32;
        let vary = |salt: i32| hash2(nth, salt, self.pal.seed) - 0.5;
        let heading = if nth % 2 == 0 { 1.0 } else { -1.0 };
        let cx = self.w as f32 * 0.5;
        let (from_x, from_y) = (-cx * 0.80 + vary(1) * 40.0, 15.0 + vary(2) * 14.0);
        let (head, env) = (out_quad(u), (u * PI).sin());
        for i in 0..40 {
            let f = i as f32 / 39.0;
            let along = head - f * 0.24;
            if along < 0.0 {
                break;
            }
            let a = (1.0 - f) * (1.0 - f) * env;
            plot(Speck {
                x: (cx + heading * (from_x + 128.0 * along)).round() as i32,
                y: (from_y + 34.0 * along + along * along * 9.0).round() as i32,
                col: if f < 0.24 { WHITE } else { self.pal.glade_warm },
                a,
                glow: a * 0.92,
            });
        }
    }

    fn birds(&self, t: f32, vis: f32, plot: &mut impl FnMut(Speck)) {
        let col = self.pal.ridge_far;
        let wrap_w = self.w as f32 + 40.0;
        for b in self.birds {
            let x = ((b.x0 + t * b.vx + 20.0).rem_euclid(wrap_w) - 20.0).round() as i32;
            let y = (b.y0 + (t * 2.2 + b.phase).sin() * b.amp).round() as i32;
            let flap = (t * 6.8 + b.phase).sin();
            let wing_y = y + i32::from(flap < -0.35) - i32::from(flap > 0.25);
            let mut cell = |x, y, a: f32| {
                plot(Speck {
                    x,
                    y,
                    col,
                    a: a * vis,
                    glow: 0.0,
                });
            };
            cell(x, y, 0.68);
            cell(x - 1, wing_y, 0.56);
            cell(x + 1, wing_y, 0.56);
            if wing_y != y {
                cell(x - 2, wing_y, 0.32);
                cell(x + 2, wing_y, 0.32);
            }
        }
    }
}

/// Threads of light drawn into the disc until it ignites.
pub(super) fn inward_wisps(
    wisps: &[InWisp],
    w: usize,
    pal: &Palette,
    t: f32,
    plot: &mut impl FnMut(Speck),
) {
    let cx = w as f32 * 0.5;
    let (tx, ty, tint) = if pal.is_night {
        let (sin, cos) = BEAD_BASE.sin_cos();
        (cx + cos * R_DISC, CY + sin * R_DISC, pal.accent)
    } else {
        (cx, CY, pal.warm_accent)
    };
    for wisp in wisps {
        let u = ((t - wisp.delay) / (T_ALIGN - wisp.delay)).clamp(0.0, 1.0);
        if u <= 0.0 || u >= 1.0 {
            continue;
        }
        let (head, env) = (in_cubic(u), (u * PI).sin());
        let mx = (wisp.x0 + tx) * 0.5;
        for i in 0..12 {
            let f = i as f32 / 11.0;
            let p = (head - f * wisp.tail).clamp(0.0, 1.0);
            let ip = 1.0 - p;
            let a = (1.0 - f) * (1.0 - f) * env * 0.78;
            plot(Speck {
                x: (ip * ip * wisp.x0 + 2.0 * ip * p * mx + p * p * tx).round() as i32,
                y: (ip * ip * wisp.y0 + 2.0 * ip * p * wisp.ctrl_y + p * p * ty).round() as i32,
                col: if f < 0.3 { WHITE } else { tint },
                a,
                glow: a * 0.8,
            });
        }
    }
}
