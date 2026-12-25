//! Pixel-aligned localized text for the splash screen.
//!
//! Uses the authored bitmap faces (`font.rs`) for Latin and Vietnamese text and
//! falls back to hinted bilevel GDI rasterization (`font_raster.rs`) for scripts
//! outside the authored catalog (such as Korean).

mod font;
mod font_raster;

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
pub(super) use font::Face;
use font::TextBitmap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub(super) struct TextStyle {
    pub face: Face,
    pub center_x: f32,
    /// Top of an unmarked letter; accents and taller scripts extend past it.
    pub top_y: f32,
    pub cell_size: f32,
    /// Only cells within this many cells of the centre are drawn.
    pub reveal_half: f32,
    pub color: Color32,
    pub shadow: Color32,
}

/// Width of `text` in cells, or 0 when it cannot be drawn.
pub(super) fn width_cells(text: &str, face: Face) -> usize {
    line_bitmap(text, face).map_or(0, |line| line.width)
}

/// Draws `text` horizontally centered, one square cell per font pixel, with a drop
/// shadow and side shadows that keep it readable over bright water.
pub(super) fn draw_line(painter: &egui::Painter, text: &str, style: TextStyle) {
    let px = style.cell_size;
    if style.color.a() == 0 || style.reveal_half <= 0.0 {
        return;
    }
    let Some(line) = line_bitmap(text, style.face) else {
        return;
    };
    // Whole-cell offsets keep the text on the same grid as the scene behind it.
    let left_cells = -((line.width / 2) as f32);
    let rows = style.face.rows() as f32;
    let top_cells = ((rows - line.height as f32) * 0.5).floor();
    let origin = Pos2::new(
        style.center_x + left_cells * px,
        style.top_y + top_cells * px,
    );
    let shown = |x: usize| (left_cells + x as f32 + 0.5).abs() <= style.reveal_half;

    let mut shadows = Vec::new();
    let mut inks = Vec::new();
    for y in 0..line.height {
        let mut x = 0;
        while x < line.width {
            if !line.ink(x, y) || !shown(x) {
                x += 1;
                continue;
            }
            let start = x;
            while x < line.width && line.ink(x, y) && shown(x) {
                x += 1;
            }
            let min = origin + Vec2::new(start as f32, y as f32) * px;
            let run = Vec2::new((x - start) as f32, 1.0) * px;
            inks.push(Rect::from_min_size(min, run));
            shadows.push(Rect::from_min_size(
                min - Vec2::new(px, 0.0),
                run + Vec2::new(2.0, 1.0) * px,
            ));
        }
    }
    for rect in shadows {
        painter.rect_filled(rect, 0.0, style.shadow);
    }
    for rect in inks {
        painter.rect_filled(rect, 0.0, style.color);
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
