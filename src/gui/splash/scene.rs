//! Syzygy Horizon scene orchestration combining static palette bakes, ambient motion,
//! sky/lake layers, wordmark engraving, curl-wind particles, and the wind-parted exit.

use super::aurora::{self, AuroraScratch};
use super::canvas::{
    BEAD_BASE, CY, DrawCtx, H, HY, HeroPhase, R_DISC, Rng, SharedTables, T_ALIGN, T_VEIL_DELAY,
    add_light, bayer, blend_px, blend_ramp, build_sky_polar, hash2, in_cubic, in_quad, lerp,
    mix_rgb, out_cubic, out_expo, out_quad, out_quart, shared, smooth,
};
use super::eclipse::{self, Plume};
use super::goat;
use super::hud::{draw_theme_chip, draw_version_divider};
use super::lake::{self, LakeScratch};
use super::mood_switch::MoodSwitch;
use super::palette::{Palette, WHITE, hex};
use super::sky_day::{self, Cirrus, CloudLobe};
use super::sparks::SparkPool;
use super::veil::{CompositeInput, build_veil_map, composite_frame, veil_progress};
use super::wordmark::{draw_equatorial_filament, draw_word_sgt};
use eframe::egui::Color32;
use std::f32::consts::PI;

use super::scene_init::{
    AmbientMote, Bird, InWisp, Star, build_day_motes, build_day_scenery, build_night_motes,
    build_plumes, build_ridges, build_stars,
};

struct WidthLayers {
    sky_ang: Vec<f32>,
    sky_dist: Vec<f32>,
    sky: Vec<u32>,
    stars: Vec<Star>,
    motes: Vec<AmbientMote>,
    plumes: Vec<Plume>,
    cirrus: Vec<Cirrus>,
    cloud_back: Vec<CloudLobe>,
    cloud_front: Vec<CloudLobe>,
    birds: Vec<Bird>,
    ridge_far: Vec<usize>,
    ridge_near: Vec<usize>,
    crag: Vec<usize>,
    in_wisps: Vec<InWisp>,
}

fn build_width_layers(pal: &Palette, w: usize) -> WidthLayers {
    let cx = w as f32 * 0.5;
    let mut rng = Rng::new(pal.seed);
    let (sky_ang, sky_dist) = build_sky_polar(w, cx);
    let mut sky = vec![0u32; w * HY];
    for y in 0..HY {
        let warped = (y as f32 / (HY - 1) as f32).powf(1.12);
        let row = y * w;
        for x in 0..w {
            // Dither only where bands meet, so each band also gets calm flat rows.
            let q = (warped * 20.0 + (bayer(x, y) - 0.5) * 0.52).floor() / 20.0;
            sky[row + x] = blend_ramp(&pal.sky, q);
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
    WidthLayers {
        sky_ang,
        sky_dist,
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
    }
}

pub(super) struct SyzygyScene {
    w: usize,
    pal: &'static Palette,
    aurora_mid: [u32; 7],
    veil_map: Option<Vec<f32>>,
    layers: WidthLayers,
    sparks: SparkPool,
    color: Vec<u32>,
    light: Vec<u32>,
    aurora_scratch: AuroraScratch,
    lake_scratch: LakeScratch,
    pixels: Vec<Color32>,
    last_frame_key: Option<(usize, u32, Option<u32>)>,
    chip_hovered: bool,
    switching: Option<MoodSwitch>,
}

impl SyzygyScene {
    pub(super) fn new(pal: &'static Palette, w: usize, skip_intro_burst: bool) -> Self {
        let aurora_mid = std::array::from_fn(|i| mix_rgb(pal.aurora_low[i], pal.aurora_up[i], 0.5));
        Self {
            w,
            pal,
            aurora_mid,
            veil_map: None,
            layers: build_width_layers(pal, w),
            sparks: SparkPool::new(pal.seed, skip_intro_burst),
            color: vec![0; w * H],
            light: vec![0; w * H],
            aurora_scratch: AuroraScratch::new(w),
            lake_scratch: LakeScratch::new(w),
            pixels: vec![Color32::BLACK; w * H],
            last_frame_key: None,
            chip_hovered: false,
            switching: None,
        }
    }

    /// Replaces the mood at time `t`, wiping over whatever is on the canvas now.
    pub(super) fn switch_mood(&mut self, pal: &'static Palette, t: f32) {
        let from = std::mem::take(&mut self.pixels);
        *self = Self::new(pal, self.w, t >= T_ALIGN);
        self.switching = Some(MoodSwitch::new(from, self.w, t));
    }

    pub(super) fn set_chip_hovered(&mut self, hovered: bool) {
        self.chip_hovered = hovered;
    }

    /// Rebuilds aspect-dependent buffers for `w` while preserving active sparks and timing.
    pub(super) fn resize(&mut self, w: usize) {
        if self.w == w {
            return;
        }
        let delta_x = w as f32 * 0.5 - self.w as f32 * 0.5;
        self.w = w;
        self.veil_map = None;
        self.layers = build_width_layers(self.pal, w);
        self.color.resize(w * H, 0);
        self.light.resize(w * H, 0);
        self.pixels.resize(w * H, Color32::BLACK);
        self.aurora_scratch.ensure_width(w);
        self.lake_scratch.ensure_width(w);
        self.sparks.shift_x(delta_x);
        self.last_frame_key = None;
    }

    pub(super) fn ensure_veil_map(&mut self) {
        if self.veil_map.is_none() {
            self.veil_map = Some(build_veil_map(self.w, self.pal, shared()));
        }
    }

    pub(super) fn palette(&self) -> &'static Palette {
        self.pal
    }

    pub(super) fn pixels(&self) -> &[Color32] {
        &self.pixels
    }

    pub(super) fn advance(&mut self, t: f32, exit_elapsed: Option<f32>) {
        if exit_elapsed.is_some() {
            self.ensure_veil_map();
        }
        let veil_map = self.veil_map.as_deref().unwrap_or(&[]);
        self.sparks
            .advance(self.w, t, exit_elapsed, self.pal, shared(), veil_map);
    }

    /// Renders `t`/`exit_elapsed` into `self.pixels`. Returns `true` if pixel bytes changed.
    pub(super) fn render(&mut self, t: f32, exit_elapsed: Option<f32>) -> bool {
        let w = self.w;
        let cx = w as f32 * 0.5;
        let key = (w, t.to_bits(), exit_elapsed.map(f32::to_bits));
        if self.last_frame_key == Some(key) {
            return false;
        }
        self.last_frame_key = Some(key);
        if exit_elapsed.is_some() {
            self.ensure_veil_map();
        }
        let tables = shared();
        let pal = self.pal;
        let breath_flash = match exit_elapsed {
            Some(e) if e < T_VEIL_DELAY => in_quad(e / T_VEIL_DELAY),
            Some(e) => (1.0 - (e - T_VEIL_DELAY) / 0.14).max(0.0),
            None => 0.0,
        };
        let veil_p = veil_progress(exit_elapsed);
        let in_exit_veil = exit_elapsed.is_some_and(|e| e >= T_VEIL_DELAY);

        if veil_p < 1.12 {
            self.color.fill(0);
            self.light.fill(0);
            self.color[..w * HY].copy_from_slice(&self.layers.sky);

            let emerge = out_cubic((t / 0.24).clamp(0.0, 1.0));
            let align_u = out_quart((t / T_ALIGN).clamp(0.0, 1.0));
            let post_align = (t - T_ALIGN).max(0.0);
            let unfurl = if t < T_ALIGN {
                lerp(0.18, 0.36, align_u)
            } else {
                let pu = (post_align / 0.48).clamp(0.0, 1.0);
                (0.36 + 0.64 * out_expo(pu) + (pu * PI).sin() * 0.04).clamp(0.0, 1.05)
            };
            let flash = if t >= T_ALIGN {
                (-post_align * 8.8).exp()
            } else {
                align_u.powi(5) * 0.34
            };
            let glade_open = if t < T_ALIGN * 0.55 {
                lerp(0.12, 0.26, (t / (T_ALIGN * 0.55)).clamp(0.0, 1.0))
            } else {
                (0.26
                    + 0.74 * out_quart(((t - T_ALIGN * 0.55) / 0.62).clamp(0.0, 1.0))
                    + breath_flash * 0.18)
                    .clamp(0.0, 1.12)
            };
            let breathe = 1.0 - breath_flash * 0.06;

            macro_rules! make_dc {
                () => {
                    DrawCtx {
                        w,
                        cx,
                        color: &mut self.color,
                        light: &mut self.light,
                        sky_ang: &self.layers.sky_ang,
                        sky_dist: &self.layers.sky_dist,
                        pal,
                        tables,
                    }
                };
            }

            if pal.is_night {
                self.draw_night_sky(tables, t, emerge);
            } else {
                let mut dc = make_dc!();
                sky_day::draw_cirrus(&mut dc, &self.layers.cirrus, t, emerge);
                sky_day::draw_crepuscular_shafts(&mut dc, t, 0.34 + 0.66 * emerge, flash);
                sky_day::draw_cloud_bank(&mut dc, &self.layers.cloud_back, t, emerge, true);
                self.draw_birds(t, emerge);
            }
            if t < T_ALIGN + 0.04 {
                self.draw_inward_wisps(t);
            }
            let phase = HeroPhase {
                t,
                align_u,
                unfurl,
                flash,
                breathe,
            };
            if pal.is_night {
                eclipse::draw_eclipse(&mut make_dc!(), &self.layers.plumes, phase);
            } else {
                let mut dc = make_dc!();
                sky_day::draw_solar_radiance(&mut dc, phase);
                sky_day::draw_cloud_bank(&mut dc, &self.layers.cloud_front, t, emerge, false);
                self.draw_day_motes(t, emerge);
            }
            {
                let mut dc = make_dc!();
                if (T_ALIGN..=1.08).contains(&t) {
                    draw_equatorial_filament(&mut dc, post_align);
                }
                sky_day::draw_ridges(&mut dc, &self.layers.ridge_far, &self.layers.ridge_near);
                goat::draw_crag(&mut dc, &self.layers.crag);
                goat::draw_standing(&mut dc, t, exit_elapsed);
                lake::draw_living_lake(&mut dc, &mut self.lake_scratch, t, glade_open);
                let veil_map = self.veil_map.as_deref().unwrap_or(&[]);
                draw_word_sgt(&mut dc, veil_map, t, breath_flash, veil_p);
            }
            self.apply_vignette_and_lift(t);

            let leave = exit_elapsed.map_or(1.0, |e| 1.0 - smooth(0.0, T_VEIL_DELAY + 0.04, e));
            let chip_a = smooth(0.74, 1.10, t) * leave;
            draw_theme_chip(&mut self.color, w, pal, chip_a, self.chip_hovered);
            draw_version_divider(&mut make_dc!(), t, exit_elapsed);
            let veil_map = self.veil_map.as_deref().unwrap_or(&[]);
            let input = CompositeInput {
                w,
                color: &self.color,
                light: &self.light,
                veil_map,
                pal,
                tables,
            };
            composite_frame(&input, exit_elapsed, veil_p, &mut self.pixels);
        } else {
            self.pixels.fill(Color32::TRANSPARENT);
        }

        let veil_map = self.veil_map.as_deref().unwrap_or(&[]);
        self.sparks
            .draw(w, &mut self.pixels, pal, veil_map, in_exit_veil, veil_p);
        goat::draw_leap(&mut self.pixels, w, pal, exit_elapsed);
        self.switching = self.switching.take().filter(|switch| {
            let rim = Color32::from_rgb(
                (pal.accent & 0xFF) as u8,
                ((pal.accent >> 8) & 0xFF) as u8,
                ((pal.accent >> 16) & 0xFF) as u8,
            );
            exit_elapsed.is_none() && switch.apply(t, w, rim, &mut self.pixels)
        });
        true
    }

    fn draw_night_sky(&mut self, tables: &SharedTables, t: f32, emerge: f32) {
        let (w, cx, pal) = (self.w, self.w as f32 * 0.5, self.pal);
        for s in &self.layers.stars {
            let tw = 0.60 + 0.40 * (t * s.speed + s.phase).sin();
            let a = s.bright * tw * (0.28 + 0.72 * emerge);
            let idx = s.y * w + s.x;
            blend_px(&mut self.color, idx, s.base, a);
            if s.tier == 2 && tw > 0.68 {
                let sa = (tw - 0.68) * 1.48 * s.bright * emerge;
                for nb in [idx - 1, idx + 1, idx - w, idx + w] {
                    blend_px(&mut self.color, nb, s.base, sa * 0.55);
                }
                add_light(&mut self.light, idx, s.base, sa * 0.74);
            } else if s.tier == 1 {
                add_light(&mut self.light, idx, s.base, a * 0.36);
            }
        }
        {
            let mut dc = DrawCtx {
                w,
                cx,
                color: &mut self.color,
                light: &mut self.light,
                sky_ang: &self.layers.sky_ang,
                sky_dist: &self.layers.sky_dist,
                pal,
                tables,
            };
            aurora::draw_aurora(
                &mut dc,
                &self.aurora_mid,
                &mut self.aurora_scratch,
                t,
                0.38 + 0.62 * emerge,
            );
        }
        let span_y = (HY - 12) as f32;
        for m in &self.layers.motes {
            let mx =
                (m.x + t * m.vx + (t * 2.0 + m.phase).sin() * 4.5).rem_euclid(w as f32) as usize;
            let my = ((m.y + t * m.vy).rem_euclid(span_y) + 4.0) as usize;
            let ma = m.bright
                * (0.55 + 0.45 * (t * 4.1 + m.phase).sin())
                * smooth(8.0, 32.0, my as f32)
                * emerge;
            let mc = if pal.embers {
                if ma > 0.6 {
                    pal.corona[5]
                } else {
                    pal.corona[4]
                }
            } else if pal.snow_motes {
                WHITE
            } else {
                pal.accent
            };
            blend_px(&mut self.color, my * w + mx, mc, ma);
            add_light(&mut self.light, my * w + mx, mc, ma * 0.65);
        }
        if t >= 1.46 {
            let ss_u = (t - 1.46).rem_euclid(6.5) / 0.48;
            let nth = ((t - 1.46) / 6.5) as i32;
            let vary = |salt: i32| hash2(nth, salt, pal.seed) - 0.5;
            let heading = if nth % 2 == 0 { 1.0 } else { -1.0 };
            let (from_x, from_y) = (-107.0 + vary(1) * 34.0, 13.0 + vary(2) * 12.0);
            if ss_u < 1.0 {
                let head_t = out_quad(ss_u);
                let env = (ss_u * PI).sin();
                for i in 0..24 {
                    let f = i as f32 / 23.0;
                    let su = head_t - f * 0.22;
                    if su < 0.0 {
                        continue;
                    }
                    let sx = (cx + heading * (from_x + 66.0 * su)).round() as i32;
                    let sy = (from_y + 20.0 * su + su * su * 4.8).round() as i32;
                    if (0..w as i32).contains(&sx) && (0..HY as i32).contains(&sy) {
                        let ta = (1.0 - f) * (1.0 - f) * env;
                        let col = if f < 0.24 { WHITE } else { pal.glade_warm };
                        let idx = sy as usize * w + sx as usize;
                        blend_px(&mut self.color, idx, col, ta);
                        add_light(&mut self.light, idx, col, ta * 0.92);
                    }
                }
            }
        }
    }

    fn draw_birds(&mut self, t: f32, emerge: f32) {
        let w = self.w;
        let col = self.pal.ridge_far;
        let wrap_w = w as f32 + 40.0;
        for b in &self.layers.birds {
            let bx = ((b.x0 + t * b.vx + 20.0).rem_euclid(wrap_w) - 20.0).round() as i32;
            let by = (b.y0 + (t * 2.2 + b.phase).sin() * b.amp).round() as i32;
            if bx < 3 || bx >= (w - 3) as i32 || by < 4 || by >= (HY - 8) as i32 {
                continue;
            }
            let flap = (t * 6.8 + b.phase).sin();
            let wy = if flap > 0.25 {
                -1
            } else if flap < -0.35 {
                1
            } else {
                0
            };
            let (b_row, w_row, bxu) = (by as usize * w, (by + wy) as usize * w, bx as usize);
            blend_px(&mut self.color, b_row + bxu, col, 0.68 * emerge);
            blend_px(&mut self.color, w_row + bxu - 1, col, 0.56 * emerge);
            blend_px(&mut self.color, w_row + bxu + 1, col, 0.56 * emerge);
            if wy != 0 {
                blend_px(&mut self.color, w_row + bxu - 2, col, 0.32 * emerge);
                blend_px(&mut self.color, w_row + bxu + 2, col, 0.32 * emerge);
            }
        }
    }

    fn draw_day_motes(&mut self, t: f32, emerge: f32) {
        let w = self.w;
        let petal = hex(0xffeaf3);
        let span_y = (HY - 10) as f32;
        for m in &self.layers.motes {
            let mx =
                (m.x + t * m.vx + (t * 2.0 + m.phase).sin() * 4.2).rem_euclid(w as f32) as usize;
            let my = ((m.y + t * m.vy + (t * 1.4 + m.phase).cos() * 2.2).rem_euclid(span_y) + 4.0)
                as usize;
            let a = m.bright * (0.45 + 0.42 * (t * 2.9 + m.phase).sin()) * emerge;
            blend_px(
                &mut self.color,
                my * w + mx,
                if self.pal.petals { petal } else { WHITE },
                a,
            );
            if m.wide && mx + 1 < w {
                blend_px(&mut self.color, my * w + mx + 1, self.pal.accent, a * 0.78);
            }
        }
    }

    fn draw_inward_wisps(&mut self, t: f32) {
        let (w, cx) = (self.w, self.w as f32 * 0.5);
        let (tx, ty) = if self.pal.is_night {
            (cx + BEAD_BASE.cos() * R_DISC, CY + BEAD_BASE.sin() * R_DISC)
        } else {
            (cx, CY)
        };
        let tint = if self.pal.is_night {
            self.pal.accent
        } else {
            self.pal.warm_accent
        };
        for wisp in &self.layers.in_wisps {
            let u = ((t - wisp.delay) / (T_ALIGN - wisp.delay)).clamp(0.0, 1.0);
            if u <= 0.0 || u >= 1.0 {
                continue;
            }
            let head = in_cubic(u);
            let env = (u * PI).sin();
            let mx = (wisp.x0 + tx) * 0.5;
            for i in 0..12 {
                let f = i as f32 / 11.0;
                let p = (head - f * wisp.tail).clamp(0.0, 1.0);
                let ip = 1.0 - p;
                let px = (ip * ip * wisp.x0 + 2.0 * ip * p * mx + p * p * tx).round() as i32;
                let py =
                    (ip * ip * wisp.y0 + 2.0 * ip * p * wisp.ctrl_y + p * p * ty).round() as i32;
                if (0..w as i32).contains(&px) && (0..HY as i32).contains(&py) {
                    let a = (1.0 - f) * (1.0 - f) * env * 0.78;
                    let col = if f < 0.3 { WHITE } else { tint };
                    let idx = py as usize * w + px as usize;
                    blend_px(&mut self.color, idx, col, a);
                    add_light(&mut self.light, idx, col, a * 0.8);
                }
            }
        }
    }

    fn apply_vignette_and_lift(&mut self, t: f32) {
        let (w, cx) = (self.w, self.w as f32 * 0.5);
        let strength = if self.pal.is_night { 0.34 } else { 0.20 };
        let outline = self.pal.word_outline;
        for y in 0..H {
            let ny = (y as f32 - H as f32 * 0.42) / (H as f32 * 0.66);
            let row = y * w;
            for x in 0..w {
                let nx = (x as f32 - cx) / (w as f32 * 0.66);
                let d2 = nx * nx + ny * ny;
                if d2 > 0.76 {
                    self.color[row + x] = mix_rgb(
                        self.color[row + x],
                        outline,
                        ((d2 - 0.76) * strength).min(0.30),
                    );
                }
            }
        }
        if t < 0.15 {
            let k = (1.0 - out_cubic(t / 0.15)) * 0.86;
            let cover = if self.pal.is_night {
                outline
            } else {
                self.pal.sky[0]
            };
            for px in &mut self.color {
                *px = mix_rgb(*px, cover, k);
            }
        }
    }
}
