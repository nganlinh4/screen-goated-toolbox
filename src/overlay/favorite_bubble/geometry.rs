//! Sizes and positions shared by the bubble and its panel.

use super::state::{BUBBLE_CSS_SIZE, BUBBLE_SIZE};
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::{POINT, RECT};

/// Takes the size the user chose, in CSS pixels, for the display at `point`.
/// Returns the size in physical pixels.
pub(super) fn choose_bubble_size(css_size: u32, point: POINT) -> i32 {
    BUBBLE_CSS_SIZE.store(css_size as i32, Ordering::SeqCst);
    let (_, size) = follow_display(point);
    size
}

/// Resizes the bubble for the display at `point`, so that it looks equally big
/// on every one. Returns whether the size changed, and the size.
pub(super) fn follow_display(point: POINT) -> (bool, i32) {
    let scale = crate::overlay::display_placement::scale_at_point(point);
    let size = scaled(BUBBLE_CSS_SIZE.load(Ordering::SeqCst), scale);
    (BUBBLE_SIZE.swap(size, Ordering::SeqCst) != size, size)
}

fn scaled(css_size: i32, scale: f64) -> i32 {
    (f64::from(css_size) * scale).round() as i32
}

/// The bubble's centre in the CSS coordinates of the panel's page.
pub(super) fn bubble_center_in_panel(
    bubble: POINT,
    bubble_size: i32,
    panel: RECT,
    scale: f64,
) -> (i32, i32) {
    (
        to_css(bubble.x + bubble_size / 2 - panel.left, scale),
        to_css(bubble.y + bubble_size / 2 - panel.top, scale),
    )
}

pub(super) fn to_css(physical: i32, scale: f64) -> i32 {
    (f64::from(physical) / scale).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bubble_looks_equally_big_at_every_scaling() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            let apparent = f64::from(scaled(28, scale)) / scale;
            assert!((apparent - 28.0).abs() <= 0.5, "{apparent} at {scale}");
        }
    }

    #[test]
    fn the_panel_blooms_from_the_bubble_at_every_scaling() {
        let bubble = POINT { x: 1800, y: 500 };
        let panel = RECT {
            left: 1400,
            top: 300,
            right: 1860,
            bottom: 760,
        };
        assert_eq!(bubble_center_in_panel(bubble, 28, panel, 1.0), (414, 214));
        assert_eq!(bubble_center_in_panel(bubble, 56, panel, 2.0), (214, 114));
    }

    #[test]
    fn fractional_scales_convert_to_css_pixels() {
        assert_eq!(to_css(200, 1.25), 160);
        assert_eq!(to_css(300, 1.5), 200);
    }
}
