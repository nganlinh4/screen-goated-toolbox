//! Syzygy Horizon scene orchestration combining cached palette bakes, ambient motion,
//! sky/lake layers, wordmark engraving, curl-wind particles, and the wind-parted exit.

use super::ambient::{Air, Speck, inward_wisps};
use super::aurora;
use super::canvas::{
    DrawCtx, H, HY, HeroPhase, SharedTables, T_ALIGN, add_light, blend_px, lerp, mix_rgb,
    out_cubic, out_expo, out_quart, over, shared, smooth,
};
use super::eclipse;
use super::goat;
use super::hud;
use super::lake;
use super::mood_switch::MoodSwitch;
use super::palette::Palette;
use super::scene_init::{Layers, Star};
use super::sky_day;
use super::sparks::SparkPool;
use super::stage_cache::{SceneScratch, StageCache};
use super::veil::{CompositeInput, T_VEIL_HOLD, VEIL_END, composite_frame, veil_progress};
use super::wordmark::{draw_equatorial_filament, draw_word_sgt};
use eframe::egui::Color32;
use std::f32::consts::PI;
use std::sync::Arc;

/// What stays the same when the mood changes.
#[derive(Clone, Copy)]
pub(super) struct Stage {
    /// Canvas width in cells; the height is always `H`.
    pub w: usize,
    /// Half the size of the app window in cells; its centre is the centre of the stage.
    pub window_half: (f32, f32),
    pub prompt: &'static str,
}

pub(super) struct SceneBody {
    stage: Stage,
    pal: &'static Palette,
    aurora_mid: [u32; 7],
    layers: Arc<Layers>,
    veil: Option<Arc<Vec<f32>>>,
    sparks: SparkPool,
    cover: Vec<f32>,
    cover_seeded: bool,
    pixels: Vec<Color32>,
    chip_hovered: bool,
    switching: Option<MoodSwitch>,
}

impl SceneBody {
    fn new(
        pal: &'static Palette,
        stage: Stage,
        cache: &mut StageCache,
        skip_intro_burst: bool,
    ) -> Self {
        Self {
            stage,
            pal,
            aurora_mid: std::array::from_fn(|i| mix_rgb(pal.aurora_low[i], pal.aurora_up[i], 0.5)),
            layers: cache.layers(pal),
            veil: cache.cached_veil(pal),
            sparks: SparkPool::new(pal.seed, skip_intro_burst),
            cover: cache.take_cover(),
            cover_seeded: false,
            pixels: cache.take_pixels(),
            chip_hovered: false,
            switching: None,
        }
    }

    pub(super) fn palette(&self) -> &'static Palette {
        self.pal
    }

    pub(super) fn pixels(&self) -> &[Color32] {
        &self.pixels
    }

    pub(super) fn close_span(&self) -> f32 {
        self.layers.outline.close_span().max(
            self.switching
                .as_ref()
                .map_or(0.0, MoodSwitch::source_close_span),
        )
    }

    pub(super) fn drop_nested_switch(&mut self, cache: &mut StageCache) {
        if let Some(switch) = self.switching.take() {
            switch.recycle_into(cache);
        }
    }

    pub(super) fn recycle_into(mut self, cache: &mut StageCache) {
        self.drop_nested_switch(cache);
        cache.recycle(self.pixels, self.cover);
    }

    fn set_chip_hovered(&mut self, hovered: bool) {
        self.chip_hovered = hovered;
        if let Some(switch) = &mut self.switching {
            switch.source_mut().set_chip_hovered(hovered);
        }
    }

    fn sync_veil(&mut self, cache: &StageCache) {
        if self.veil.is_none() {
            self.veil = cache.cached_veil(self.pal);
        }
        if let Some(switch) = &mut self.switching {
            switch.source_mut().sync_veil(cache);
        }
    }

    fn advance_with(&mut self, cache: &mut StageCache, t: f32, exit_elapsed: Option<f32>) {
        if exit_elapsed.is_some() && self.veil.is_none() {
            self.veil = Some(cache.ensure_veil(self.pal));
        }
        let veil_map = self.veil.as_deref().map_or(&[][..], Vec::as_slice);
        self.sparks
            .advance(self.stage.w, t, exit_elapsed, self.pal, shared(), veil_map);
        if let Some(switch) = &mut self.switching {
            switch.source_mut().advance_with(cache, t, None);
        }
    }

    fn render_body_only(&mut self, scratch: &mut SceneScratch, t: f32, exit_elapsed: Option<f32>) {
        let w = self.stage.w;
        let tables = shared();
        let pal = self.pal;
        let veil_p = veil_progress(exit_elapsed);
        let in_exit_veil = exit_elapsed.is_some();
        let emerge = out_cubic((t / 0.24).clamp(0.0, 1.0));
        if veil_p < VEIL_END {
            let veil_map = self.veil.as_deref().map_or(&[][..], Vec::as_slice);
            let has_rim = draw_scene(
                self.layers.as_ref(),
                &self.aurora_mid,
                pal,
                w,
                scratch,
                &mut self.cover,
                &mut self.cover_seeded,
                veil_map,
                tables,
                t,
                emerge,
                exit_elapsed,
                veil_p,
            );
            let input = CompositeInput {
                w,
                color: &scratch.color,
                light: &scratch.light,
                cover: &self.cover,
                rim: &scratch.rim,
                has_rim,
                outline: &self.layers.outline,
                light_radius: self.layers.outline.light_radius(t),
                veil_map,
                pal,
                tables,
            };
            composite_frame(&input, exit_elapsed, veil_p, &mut self.pixels);
            self.draw_loose_air(t, emerge, exit_elapsed);
        } else {
            self.pixels.fill(Color32::TRANSPARENT);
        }

        let veil_map = self.veil.as_deref().map_or(&[][..], Vec::as_slice);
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
    }

    fn render_with_scratch(
        &mut self,
        scratch: &mut SceneScratch,
        t: f32,
        exit_elapsed: Option<f32>,
    ) {
        self.render_body_only(scratch, t, exit_elapsed);
        if let Some(mut switch) = self.switching.take() {
            let w = self.stage.w;
            let veil_p = veil_progress(exit_elapsed);
            if !switch.is_done(t, w, veil_p) {
                let from_exit = exit_elapsed.map(|e| e.min(T_VEIL_HOLD));
                switch
                    .source_mut()
                    .render_with_scratch(scratch, t, from_exit);
                let veil_map = self.veil.as_deref().map_or(&[][..], Vec::as_slice);
                if switch.apply(t, w, self.pal.accent, veil_map, veil_p, &mut self.pixels) {
                    self.switching = Some(switch);
                }
            }
        }
    }

    fn render_with(&mut self, cache: &mut StageCache, t: f32, exit_elapsed: Option<f32>) {
        if exit_elapsed.is_some() && self.veil.is_none() {
            self.veil = Some(cache.ensure_veil(self.pal));
        }
        let w = self.stage.w;
        let veil_p = veil_progress(exit_elapsed);
        if let Some(mut switch) = self.switching.take() {
            if switch.is_done(t, w, veil_p) {
                switch.recycle_into(cache);
                self.render_body_only(&mut cache.scratch, t, exit_elapsed);
                return;
            }
            let from_exit = exit_elapsed.map(|e| e.min(T_VEIL_HOLD));
            if from_exit.is_some() && switch.source_mut().veil.is_none() {
                let from_pal = switch.source_palette();
                switch.source_mut().veil = Some(cache.ensure_veil(from_pal));
            }
            cache.ensure_wipe_scratch();
            let (primary, secondary) = (
                &mut cache.scratch,
                cache.wipe_scratch.as_mut().expect("wipe scratch allocated"),
            );
            let source = switch.source_mut();
            std::thread::scope(|scope| {
                let bg = scope.spawn(|| source.render_with_scratch(secondary, t, from_exit));
                self.render_body_only(primary, t, exit_elapsed);
                let _ = bg.join();
            });
            let veil_map = self.veil.as_deref().map_or(&[][..], Vec::as_slice);
            if switch.apply(t, w, self.pal.accent, veil_map, veil_p, &mut self.pixels) {
                self.switching = Some(switch);
            } else {
                switch.recycle_into(cache);
            }
        } else {
            self.render_body_only(&mut cache.scratch, t, exit_elapsed);
        }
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
        let spill_tbl = outline.spill_table();
        let spread_tbl = outline.spread_table();
        let settled_spill = outline.spill_settled(light_radius);
        let air = Air {
            w,
            pal: self.pal,
            motes: &self.layers.motes,
            birds: &self.layers.birds,
        };
        air.draw(t, 1.0, &mut |speck: Speck| {
            if (0..w as i32).contains(&speck.x) && (0..H as i32).contains(&speck.y) {
                let idx = speck.y as usize * w + speck.x as usize;
                let s = if settled_spill {
                    spill_tbl[idx]
                } else {
                    spill_tbl[idx] * smooth(0.0, 60.0, light_radius - spread_tbl[idx])
                };
                let a = speck.a * vis * (1.0 - cover[idx]) * s;
                pixels[idx] = over(pixels[idx], speck.col, a);
            }
        });
    }
}

pub(super) struct SyzygyScene {
    cache: StageCache,
    body: SceneBody,
}

impl SyzygyScene {
    pub(super) fn new(pal: &'static Palette, stage: Stage, skip_intro_burst: bool) -> Self {
        let mut cache = StageCache::new(stage);
        let body = SceneBody::new(pal, stage, &mut cache, skip_intro_burst);
        Self { cache, body }
    }

    /// Replaces the mood at time `t`, keeping the previous scene live during the wipe.
    pub(super) fn switch_mood(&mut self, pal: &'static Palette, t: f32) {
        self.cache.poll_veils();
        let next = SceneBody::new(pal, self.body.stage, &mut self.cache, t >= T_ALIGN);
        let mut prev = std::mem::replace(&mut self.body, next);
        if let Some(inner) = &mut prev.switching {
            inner.cap_nesting(&mut self.cache);
        }
        self.body.switching = Some(MoodSwitch::new(Box::new(prev), self.body.stage.w, t));
        self.cache.request_veil(pal);
    }

    pub(super) fn is_switching(&self) -> bool {
        self.body.switching.is_some()
    }

    pub(super) fn mood_blend(&self, t: f32) -> Option<(&'static Palette, f32)> {
        self.body
            .switching
            .as_ref()
            .map(|switch| (switch.source_palette(), switch.progress(t)))
    }

    pub(super) fn set_chip_hovered(&mut self, hovered: bool) {
        self.body.set_chip_hovered(hovered);
    }

    pub(super) fn chip_hovered(&self) -> bool {
        self.body.chip_hovered
    }

    pub(super) fn prewarm_veil(&mut self) {
        self.cache.request_veil(self.body.pal);
    }

    pub(super) fn poll_veil(&mut self) {
        self.cache.poll_veils();
        self.body.sync_veil(&self.cache);
    }

    #[cfg(test)]
    pub(super) fn ensure_veil_map(&mut self) {
        if self.body.veil.is_none() {
            self.body.veil = Some(self.cache.ensure_veil(self.body.pal));
        }
    }

    pub(super) fn palette(&self) -> &'static Palette {
        self.body.pal
    }

    /// Seconds needed to softly close over an oversized app window before the veil opens.
    pub(super) fn close_span(&self) -> f32 {
        self.body.close_span()
    }

    /// Premultiplied RGBA cells, row by row.
    pub(super) fn pixels(&self) -> &[Color32] {
        self.body.pixels()
    }

    pub(super) fn advance(&mut self, t: f32, exit_elapsed: Option<f32>) {
        self.cache.poll_veils();
        self.body.sync_veil(&self.cache);
        self.body.advance_with(&mut self.cache, t, exit_elapsed);
    }

    /// Renders the moment `t`/`exit_elapsed` into the pixels.
    pub(super) fn render(&mut self, t: f32, exit_elapsed: Option<f32>) {
        self.cache.poll_veils();
        self.body.sync_veil(&self.cache);
        self.body.render_with(&mut self.cache, t, exit_elapsed);
    }

    #[cfg(test)]
    pub(super) fn cache_stats(&self) -> (usize, usize, usize, usize) {
        self.cache.stats()
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_scene(
    layers: &Layers,
    aurora_mid: &[u32; 7],
    pal: &'static Palette,
    w: usize,
    scratch: &mut SceneScratch,
    cover: &mut [f32],
    cover_seeded: &mut bool,
    veil_map: &[f32],
    tables: &'static SharedTables,
    t: f32,
    emerge: f32,
    exit_elapsed: Option<f32>,
    veil_p: f32,
) -> bool {
    scratch.light[..w * (HY + 66).min(H)].fill(0);
    scratch.body.fill(0.0);
    scratch.color[..w * HY].copy_from_slice(&layers.sky);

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
        (0.26 + 0.74 * out_quart(((t - T_ALIGN * 0.55) / 0.62).clamp(0.0, 1.0))).clamp(0.0, 1.12)
    };
    let phase = HeroPhase {
        t,
        align_u,
        unfurl,
        flash,
    };

    let dc = &mut DrawCtx {
        w,
        cx: w as f32 * 0.5,
        color: &mut scratch.color,
        light: &mut scratch.light,
        body: &mut scratch.body,
        sky_ang: &layers.sky_polar.ang,
        sky_dist: &layers.sky_polar.dist,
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
        aurora::draw_aurora(dc, aurora_mid, &mut scratch.aurora, t, 0.38 + 0.62 * emerge);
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
    let close_span = layers.outline.close_span();
    let close_amount = match exit_elapsed {
        Some(e) if close_span > 0.0 => (e / close_span).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let has_rim = layers.outline.update(
        t,
        close_amount,
        &scratch.body,
        cover,
        &mut scratch.rim,
        cover_seeded,
    );
    let dc = &mut DrawCtx {
        w,
        cx: w as f32 * 0.5,
        color: &mut scratch.color,
        light: &mut scratch.light,
        body: &mut scratch.body,
        sky_ang: &layers.sky_polar.ang,
        sky_dist: &layers.sky_polar.dist,
        pal,
        tables,
    };
    lake::draw_living_lake(
        dc,
        &mut scratch.lake,
        cover,
        veil_map,
        veil_p,
        t,
        glade_open,
    );
    draw_word_sgt(dc, veil_map, t, veil_p);
    hud::draw_divider(dc, t, exit_elapsed);
    has_rim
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
