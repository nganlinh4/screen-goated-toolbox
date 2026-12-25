//! Syzygy Horizon scene orchestration combining static palette bakes, ambient motion,
//! sky/lake layers, wordmark engraving, curl-wind particles, and the wind-parted exit.

use super::ambient::{Air, Speck, inward_wisps};
use super::aurora::{self, AuroraScratch};
use super::canvas::{
    CY, DrawCtx, H, HY, HeroPhase, Rng, SharedTables, T_ALIGN, T_VEIL_DELAY, add_light, bayer,
    blend_px, blend_ramp, build_sky_polar, in_quad, lerp, mix_rgb, out_cubic, out_expo, out_quart,
    over, shared, smooth,
};
use super::eclipse::{self, Plume};
use super::goat;
use super::hud;
use super::lake::{self, LakeScratch};
use super::mood_switch::MoodSwitch;
use super::outline::Outline;
use super::palette::Palette;
use super::scene_init::{
    AmbientMote, Bird, InWisp, Star, build_day_motes, build_day_scenery, build_night_motes,
    build_plumes, build_ridges, build_stars,
};
use super::sky_day::{self, Cirrus, CloudLobe};
use super::sparks::SparkPool;
use super::veil::{CompositeInput, build_veil_map, composite_frame, veil_progress};
use super::wordmark::{draw_equatorial_filament, draw_word_sgt};
use eframe::egui::Color32;
use std::f32::consts::PI;

/// The scene closes over the app window this quickly before it parts there.
pub(super) const CLOSE_SPAN: f32 = T_VEIL_DELAY * 0.8;

struct Layers {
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
    outline: Outline,
}

fn build_layers(pal: &Palette, w: usize) -> Layers {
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
    Layers {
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
        outline: Outline::new(w, pal, shared()),
    }
}

/// What stays the same when the mood changes.
#[derive(Clone, Copy)]
pub(super) struct Stage {
    /// Canvas width in cells; the height is always `H`.
    pub w: usize,
    /// Half the size of the app window in cells; its centre is the centre of the stage.
    pub window_half: (f32, f32),
    pub prompt: &'static str,
}

pub(super) struct SyzygyScene {
    stage: Stage,
    pal: &'static Palette,
    aurora_mid: [u32; 7],
    veil_map: Option<Vec<f32>>,
    layers: Layers,
    sparks: SparkPool,
    color: Vec<u32>,
    light: Vec<u32>,
    body: Vec<f32>,
    cover: Vec<f32>,
    rim: Vec<f32>,
    aurora_scratch: AuroraScratch,
    lake_scratch: LakeScratch,
    pixels: Vec<Color32>,
    chip_hovered: bool,
    switching: Option<MoodSwitch>,
}

impl SyzygyScene {
    pub(super) fn new(pal: &'static Palette, stage: Stage, skip_intro_burst: bool) -> Self {
        let w = stage.w;
        Self {
            stage,
            pal,
            aurora_mid: std::array::from_fn(|i| mix_rgb(pal.aurora_low[i], pal.aurora_up[i], 0.5)),
            veil_map: None,
            layers: build_layers(pal, w),
            sparks: SparkPool::new(pal.seed, skip_intro_burst),
            color: vec![0; w * H],
            light: vec![0; w * H],
            body: vec![0.0; w * HY],
            cover: vec![0.0; w * H],
            rim: vec![0.0; w * H],
            aurora_scratch: AuroraScratch::new(w),
            lake_scratch: LakeScratch::new(w),
            pixels: vec![Color32::TRANSPARENT; w * H],
            chip_hovered: false,
            switching: None,
        }
    }

    /// Replaces the mood at time `t`, wiping over whatever is on the canvas now.
    pub(super) fn switch_mood(&mut self, pal: &'static Palette, t: f32) {
        let from = std::mem::take(&mut self.pixels);
        *self = Self::new(pal, self.stage, t >= T_ALIGN);
        self.switching = Some(MoodSwitch::new(from, self.stage.w, t));
    }

    pub(super) fn set_chip_hovered(&mut self, hovered: bool) {
        self.chip_hovered = hovered;
    }

    pub(super) fn chip_hovered(&self) -> bool {
        self.chip_hovered
    }

    pub(super) fn ensure_veil_map(&mut self) {
        if self.veil_map.is_none() {
            self.veil_map = Some(build_veil_map(self.stage.w, self.pal, shared()));
        }
    }

    pub(super) fn palette(&self) -> &'static Palette {
        self.pal
    }

    /// Premultiplied RGBA cells, row by row.
    pub(super) fn pixels(&self) -> &[Color32] {
        &self.pixels
    }

    pub(super) fn advance(&mut self, t: f32, exit_elapsed: Option<f32>) {
        if exit_elapsed.is_some() {
            self.ensure_veil_map();
        }
        let veil_map = self.veil_map.as_deref().unwrap_or(&[]);
        self.sparks
            .advance(self.stage.w, t, exit_elapsed, self.pal, shared(), veil_map);
    }

    /// Renders the moment `t`/`exit_elapsed` into the pixels.
    pub(super) fn render(&mut self, t: f32, exit_elapsed: Option<f32>) {
        let w = self.stage.w;
        if exit_elapsed.is_some() {
            self.ensure_veil_map();
        }
        let tables = shared();
        let pal = self.pal;
        let veil_p = veil_progress(exit_elapsed);
        let in_exit_veil = exit_elapsed.is_some_and(|e| e >= T_VEIL_DELAY);
        let emerge = out_cubic((t / 0.24).clamp(0.0, 1.0));

        if veil_p < 1.12 {
            self.draw_scene(tables, t, emerge, exit_elapsed, veil_p);
            let (cover, rim) = (&mut self.cover, &mut self.rim);
            self.layers.outline.update(t, &self.body, cover, rim);
            if let Some(e) = exit_elapsed {
                let closed = e / CLOSE_SPAN;
                let window = self.stage.window_half;
                self.layers
                    .outline
                    .close_over(window, closed, &mut self.cover);
            }
            let input = CompositeInput {
                w,
                color: &self.color,
                light: &self.light,
                cover: &self.cover,
                rim: &self.rim,
                outline: &self.layers.outline,
                light_radius: self.layers.outline.light_radius(t),
                veil_map: self.veil_map.as_deref().unwrap_or(&[]),
                pal,
                tables,
            };
            composite_frame(&input, exit_elapsed, veil_p, &mut self.pixels);
            self.draw_loose_air(t, emerge, exit_elapsed);
        } else {
            self.pixels.fill(Color32::TRANSPARENT);
        }

        let veil_map = self.veil_map.as_deref().unwrap_or(&[]);
        self.sparks
            .draw(w, &mut self.pixels, pal, veil_map, in_exit_veil, veil_p);
        hud::draw(
            &mut self.pixels,
            w,
            pal,
            &hud::Hud {
                prompt: self.stage.prompt,
                chip_hovered: self.chip_hovered,
                t,
                exit_elapsed,
            },
        );
        self.switching = self.switching.take().filter(|switch| {
            exit_elapsed.is_none() && switch.apply(t, w, pal.accent, &mut self.pixels)
        });
    }

    fn draw_scene(
        &mut self,
        tables: &'static SharedTables,
        t: f32,
        emerge: f32,
        exit_elapsed: Option<f32>,
        veil_p: f32,
    ) {
        let w = self.stage.w;
        let pal = self.pal;
        let breath_flash = match exit_elapsed {
            Some(e) if e < T_VEIL_DELAY => in_quad(e / T_VEIL_DELAY),
            Some(e) => (1.0 - (e - T_VEIL_DELAY) / 0.14).max(0.0),
            None => 0.0,
        };
        self.light.fill(0);
        self.body.fill(0.0);
        self.color[..w * HY].copy_from_slice(&self.layers.sky);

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
        let phase = HeroPhase {
            t,
            align_u,
            unfurl,
            flash,
            breathe: 1.0 - breath_flash * 0.06,
        };

        let layers = &self.layers;
        let dc = &mut DrawCtx {
            w,
            cx: w as f32 * 0.5,
            color: &mut self.color,
            light: &mut self.light,
            body: &mut self.body,
            sky_ang: &layers.sky_ang,
            sky_dist: &layers.sky_dist,
            pal,
            tables,
        };
        let air = Air {
            w,
            pal,
            motes: &layers.motes,
            birds: &layers.birds,
        };
        if pal.is_night {
            draw_stars(dc, &layers.stars, t, emerge);
            aurora::draw_aurora(
                dc,
                &self.aurora_mid,
                &mut self.aurora_scratch,
                t,
                0.38 + 0.62 * emerge,
            );
            air.draw(t, emerge, &mut |speck| plot_in_sky(dc, &speck));
        } else {
            sky_day::draw_cirrus(dc, &layers.cirrus, t, emerge);
            sky_day::draw_crepuscular_shafts(dc, t, 0.34 + 0.66 * emerge, flash);
            sky_day::draw_cloud_bank(dc, &layers.cloud_back, t, emerge, true);
        }
        if t < T_ALIGN + 0.04 {
            inward_wisps(&layers.in_wisps, w, pal, t, &mut |speck| {
                plot_in_sky(dc, &speck);
            });
        }
        if pal.is_night {
            eclipse::draw_eclipse(dc, &layers.plumes, phase);
        } else {
            sky_day::draw_solar_radiance(dc, phase);
            sky_day::draw_cloud_bank(dc, &layers.cloud_front, t, emerge, false);
            air.draw(t, emerge, &mut |speck| plot_in_sky(dc, &speck));
        }
        if (T_ALIGN..=1.08).contains(&t) {
            draw_equatorial_filament(dc, post_align);
        }
        sky_day::draw_ridges(dc, &layers.ridge_far, &layers.ridge_near);
        goat::draw_crag(dc, &layers.crag);
        goat::draw_goat(dc, t, exit_elapsed);
        lake::draw_living_lake(dc, &mut self.lake_scratch, t, glade_open);
        let veil_map = self.veil_map.as_deref().unwrap_or(&[]);
        draw_word_sgt(dc, veil_map, t, breath_flash, veil_p);
        hud::draw_divider(dc, t, exit_elapsed);
    }

    /// Lets motes, birds, and shooting stars carry on past the edge, over the desktop.
    fn draw_loose_air(&mut self, t: f32, emerge: f32, exit_elapsed: Option<f32>) {
        let w = self.stage.w;
        let vis = emerge
            * smooth(T_ALIGN, T_ALIGN + 0.5, t)
            * exit_elapsed.map_or(1.0, |e| 1.0 - smooth(0.0, 0.30, e));
        if vis <= 0.01 {
            return;
        }
        let (cover, outline, pixels) = (&self.cover, &self.layers.outline, &mut self.pixels);
        let light_radius = outline.light_radius(t);
        let air = Air {
            w,
            pal: self.pal,
            motes: &self.layers.motes,
            birds: &self.layers.birds,
        };
        air.draw(t, 1.0, &mut |speck: Speck| {
            if (0..w as i32).contains(&speck.x) && (0..H as i32).contains(&speck.y) {
                let idx = speck.y as usize * w + speck.x as usize;
                let a = speck.a * vis * (1.0 - cover[idx]) * outline.spill(idx, light_radius);
                pixels[idx] = over(pixels[idx], speck.col, a);
            }
        });
    }
}

fn plot_in_sky(dc: &mut DrawCtx<'_>, speck: &Speck) {
    if (0..dc.w as i32).contains(&speck.x) && (0..HY as i32).contains(&speck.y) {
        let idx = speck.y as usize * dc.w + speck.x as usize;
        blend_px(dc.color, idx, speck.col, speck.a);
        add_light(dc.light, idx, speck.col, speck.glow);
    }
}

fn draw_stars(dc: &mut DrawCtx<'_>, stars: &[Star], t: f32, emerge: f32) {
    let w = dc.w;
    for s in stars {
        let tw = 0.60 + 0.40 * (t * s.speed + s.phase).sin();
        let a = s.bright * tw * (0.28 + 0.72 * emerge);
        let idx = s.y * w + s.x;
        blend_px(dc.color, idx, s.base, a);
        if s.tier == 2 && tw > 0.68 {
            let sa = (tw - 0.68) * 1.48 * s.bright * emerge;
            for nb in [idx - 1, idx + 1, idx - w, idx + w] {
                blend_px(dc.color, nb, s.base, sa * 0.55);
            }
            add_light(dc.light, idx, s.base, sa * 0.74);
        } else if s.tier == 1 {
            add_light(dc.light, idx, s.base, a * 0.36);
        }
    }
}
