//! Radial dithered wipe from one live mood scene to the next when the theme is switched.

use super::canvas::{BAYER4, CY, H, out_quad, over};
use super::palette::Palette;
use super::scene::SceneBody;
use super::stage_cache::StageCache;
use super::veil::VEIL_END;
use eframe::egui::Color32;

const DURATION: f32 = 0.70;

pub(super) struct MoodSwitch {
    from: Box<SceneBody>,
    w: usize,
    started: f32,
}

impl MoodSwitch {
    pub(super) fn new(from: Box<SceneBody>, w: usize, started: f32) -> Self {
        Self { from, w, started }
    }

    pub(super) fn source_mut(&mut self) -> &mut SceneBody {
        &mut self.from
    }

    pub(super) fn source_palette(&self) -> &'static Palette {
        self.from.palette()
    }

    pub(super) fn source_close_span(&self) -> f32 {
        self.from.close_span()
    }

    pub(super) fn progress(&self, t: f32) -> f32 {
        ((t - self.started) / DURATION).clamp(0.0, 1.0)
    }

    pub(super) fn is_done(&self, t: f32, w: usize, veil_p: f32) -> bool {
        (t - self.started) / DURATION >= 1.0 || self.w != w || veil_p >= VEIL_END
    }

    pub(super) fn cap_nesting(&mut self, cache: &mut StageCache) {
        self.from.drop_nested_switch(cache);
    }

    pub(super) fn recycle_into(self, cache: &mut StageCache) {
        self.from.recycle_into(cache);
    }

    /// Restores the live old mood wherever the wipe has not arrived yet. Returns `false`
    /// once nothing of it is left or the exit veil has cleared the scene.
    pub(super) fn apply(
        &self,
        t: f32,
        w: usize,
        rim: u32,
        veil_map: &[f32],
        veil_p: f32,
        pixels: &mut [Color32],
    ) -> bool {
        let u = (t - self.started) / DURATION;
        if u >= 1.0 || self.w != w || veil_p >= VEIL_END {
            return false;
        }
        let from_px = self.from.pixels();
        let cx = w as f32 * 0.5;
        let reach = cx.hypot(H as f32 - CY);
        let inv_reach = 1.0 / reach;
        let front = out_quad(u) * 1.16 - 0.04;
        let min_r = (front - 0.12).max(0.0) * reach;
        let max_r = (front + 0.03).max(0.0) * reach;
        let min_r2 = min_r * min_r;
        let max_r2 = max_r * max_r;
        let has_veil = !veil_map.is_empty();
        let veil_cut = veil_p + 0.017;
        for y in 0..H {
            let row = y * w;
            let dy = y as f32 - CY;
            let dy2 = dy * dy;
            let bayer_row = (y & 3) * 4;
            for x in 0..w {
                let idx = row + x;
                if has_veil && veil_map[idx] < veil_cut {
                    continue;
                }
                let dx = x as f32 - cx;
                let d2 = dx * dx + dy2;
                if d2 < min_r2 {
                    continue;
                }
                if d2 > max_r2 {
                    pixels[idx] = from_px[idx];
                    continue;
                }
                let dist = d2.sqrt() * inv_reach;
                let ahead = dist + BAYER4[bayer_row + (x & 3)] * 0.12 - front;
                if ahead > 0.03 {
                    pixels[idx] = from_px[idx];
                } else if ahead > 0.0 {
                    pixels[idx] = over(pixels[idx], rim, pixels[idx].a() as f32 * (1.0 / 255.0));
                }
            }
        }
        true
    }
}
