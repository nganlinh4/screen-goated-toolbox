//! Pixel-aligned localized footer text for the splash screen.
//!
//! Uses the authored bitmap font (`font.rs`) for Latin and Vietnamese text and
//! falls back to hinted bilevel GDI rasterization (`font_raster.rs`) for scripts
//! outside the authored catalog (such as Korean).

mod font;
mod font_raster;

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use font::TextBitmap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub(super) struct FooterStyle {
    pub center_x: f32,
    pub top_y: f32,
    pub cell_size: f32,
    pub max_rows: f32,
    pub color: Color32,
    pub shadow: Color32,
}

/// Draws `text` horizontally centered on `style.center_x` anchored at logical `style.top_y`,
/// using square pixel cells matched to `style.cell_size` (shrinking tall rasterized
/// scripts cleanly into `style.max_rows` canvas rows so they never crowd the hairline).
pub(super) fn draw_footer_line(painter: &egui::Painter, text: &str, style: FooterStyle) {
    let FooterStyle {
        center_x,
        top_y,
        cell_size,
        max_rows,
        color,
        shadow,
    } = style;
    if color.a() == 0 {
        return;
    }
    let Some(line) = line_bitmap(text) else {
        return;
    };
    let px = if line.height as f32 > max_rows {
        cell_size * (max_rows / line.height as f32)
    } else {
        cell_size
    };
    let draw_h = line.height as f32 * px;
    let draw_w = line.width as f32 * px;
    let left = (center_x - draw_w * 0.5).round();
    let top = (top_y + (5.0 * cell_size - draw_h) * 0.5).round();

    for y in 0..line.height {
        let mut x = 0;
        while x < line.width {
            if !line.ink(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            while x < line.width && line.ink(x, y) {
                x += 1;
            }
            let min = Pos2::new(left + start as f32 * px, top + y as f32 * px);
            let run = Vec2::new((x - start) as f32 * px, px);
            if shadow.a() > 0 {
                painter.rect_filled(
                    Rect::from_min_size(min + Vec2::new(0.0, px), run),
                    0.0,
                    shadow,
                );
            }
            painter.rect_filled(Rect::from_min_size(min, run), 0.0, color);
        }
    }
}

fn line_bitmap(s: &str) -> Option<Rc<TextBitmap>> {
    thread_local! {
        static CACHE: RefCell<HashMap<String, Option<Rc<TextBitmap>>>> = RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry(s.to_owned())
            .or_insert_with(|| {
                font::layout(s, true)
                    .or_else(|| font_raster::rasterize(s))
                    .map(Rc::new)
            })
            .clone()
    })
}
