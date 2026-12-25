//! Radial dithered wipe from one mood to the next when the theme is switched.

use super::canvas::{CY, H, bayer, out_quad, over};
use eframe::egui::Color32;

const DURATION: f32 = 0.70;

pub(super) struct MoodSwitch {
    from: Vec<Color32>,
    w: usize,
    started: f32,
}

impl MoodSwitch {
    pub(super) fn new(from: Vec<Color32>, w: usize, started: f32) -> Self {
        Self { from, w, started }
    }

    /// Restores the old mood wherever the wipe has not arrived yet. Returns `false`
    /// once nothing of it is left.
    pub(super) fn apply(&self, t: f32, w: usize, rim: u32, pixels: &mut [Color32]) -> bool {
        let u = (t - self.started) / DURATION;
        if u >= 1.0 || self.w != w {
            return false;
        }
        let cx = w as f32 * 0.5;
        let reach = cx.hypot(H as f32 - CY);
        let front = out_quad(u) * 1.16 - 0.04;
        for y in 0..H {
            for x in 0..w {
                let dist = (x as f32 - cx).hypot(y as f32 - CY) / reach;
                let ahead = dist + bayer(x, y) * 0.12 - front;
                let idx = y * w + x;
                if ahead > 0.03 {
                    pixels[idx] = self.from[idx];
                } else if ahead > 0.0 {
                    pixels[idx] = over(pixels[idx], rim, pixels[idx].a() as f32 / 255.0);
                }
            }
        }
        true
    }
}
