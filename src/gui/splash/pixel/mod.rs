//! Pixel-aligned localized text for the splash screen.
//!
//! Uses the authored bitmap faces (`font.rs`) for Latin and Vietnamese text and
//! falls back to hinted bilevel GDI rasterization (`font_raster.rs`) for scripts
//! outside the authored catalog (such as Korean).

mod font;
mod font_raster;

use super::canvas::{H, over};
use eframe::egui::Color32;
pub(super) use font::Face;
use font::TextBitmap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub(super) struct TextStyle {
    pub face: Face,
    /// Row of the top of an unmarked letter; accents and taller scripts extend past it.
    pub top: i32,
    /// Only cells within this many cells of the centre are drawn.
    pub reveal_half: f32,
    pub ink: u32,
    pub shadow: u32,
    pub alpha: f32,
}

/// Width of `text` in cells, or 0 when it cannot be drawn.
pub(super) fn width_cells(text: &str, face: Face) -> usize {
    line_bitmap(text, face).map_or(0, |line| line.width)
}

/// Draws `text` centred on a canvas `w` cells wide, one cell per font pixel, with a drop
/// shadow and side shadows that keep it readable over bright water.
pub(super) fn draw_line(pixels: &mut [Color32], w: usize, text: &str, style: &TextStyle) {
    if style.alpha <= 0.01 || style.reveal_half <= 0.0 {
        return;
    }
    let Some(line) = line_bitmap(text, style.face) else {
        return;
    };
    let half = (line.width / 2) as i32;
    let left = w as i32 / 2 - half;
    let top = style.top + (style.face.rows() as i32 - line.height as i32).div_euclid(2);
    let ink = |x: i32, y: i32| {
        (0..line.width as i32).contains(&x)
            && (0..line.height as i32).contains(&y)
            && ((x - half) as f32 + 0.5).abs() <= style.reveal_half
            && line.ink(x as usize, y as usize)
    };
    for y in 0..=line.height as i32 {
        for x in -1..=line.width as i32 {
            let (px, py) = (left + x, top + y);
            if !(0..w as i32).contains(&px) || !(0..H as i32).contains(&py) {
                continue;
            }
            let (col, a) = if ink(x, y) {
                (style.ink, 1.0)
            } else if (-1..=1).any(|dx| ink(x + dx, y) || ink(x + dx, y - 1)) {
                (style.shadow, 0.85)
            } else {
                continue;
            };
            let idx = py as usize * w + px as usize;
            pixels[idx] = over(pixels[idx], col, a * style.alpha);
        }
    }
}

fn line_bitmap(s: &str, face: Face) -> Option<Rc<TextBitmap>> {
    type Cache = HashMap<(String, Face), Option<Rc<TextBitmap>>>;
    thread_local! {
        static CACHE: RefCell<Cache> = RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((s.to_owned(), face))
            .or_insert_with(|| {
                font::layout(s, face)
                    .or_else(|| font_raster::rasterize(s))
                    .map(Rc::new)
            })
            .clone()
    })
}
