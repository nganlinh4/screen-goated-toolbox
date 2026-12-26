//! Portable geometry primitives shared by screen capture, controls, and overlays.

use serde::{Deserialize, Serialize};

/// A rectangle in physical screen pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub fn from_edges(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }

    pub fn right(self) -> i32 {
        self.left + self.width
    }

    pub fn bottom(self) -> i32 {
        self.top + self.height
    }

    pub fn center(self) -> (i32, i32) {
        (self.left + self.width / 2, self.top + self.height / 2)
    }

    pub fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub fn pixel_area(self) -> i64 {
        i64::from(self.width.max(0)) * i64::from(self.height.max(0))
    }

    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        (self.left..self.left + self.width).contains(&x)
            && (self.top..self.top + self.height).contains(&y)
    }

    pub fn overlaps(self, other: Self) -> bool {
        !self.clipped_to(other).is_empty()
    }

    /// About a small button, for a place that has no size of its own.
    pub fn around((x, y): (i32, i32)) -> Self {
        Self {
            left: x - 14,
            top: y - 14,
            width: 28,
            height: 28,
        }
    }

    /// The button around a word is somewhat larger than the word.
    pub fn with_margin(self) -> Self {
        Self {
            left: self.left - 2 * self.height,
            top: self.top - self.height / 2,
            width: self.width + 4 * self.height,
            height: 2 * self.height,
        }
    }

    /// The part of `self` inside `other`; empty when they do not touch.
    pub fn clipped_to(self, other: Self) -> Self {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        let right = (self.left + self.width).min(other.left + other.width);
        let bottom = (self.top + self.height).min(other.top + other.height);
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }

    /// Clamp `self` into `bounds` (alias of [`Self::clipped_to`] returning an
    /// empty rectangle with zero dimensions when disjoint).
    pub fn clamp_to(self, bounds: Self) -> Self {
        let clipped = self.clipped_to(bounds);
        if clipped.is_empty() {
            Self {
                left: clipped.left,
                top: clipped.top,
                width: 0,
                height: 0,
            }
        } else {
            clipped
        }
    }

    /// Intersection over union in `0.0..=1.0`.
    pub fn iou(self, other: Self) -> f64 {
        let inter = self.clipped_to(other).pixel_area() as f64;
        if inter <= 0.0 {
            return 0.0;
        }
        let union = self.pixel_area() as f64 + other.pixel_area() as f64 - inter;
        if union <= 0.0 { 0.0 } else { inter / union }
    }

    /// Share of the smaller rectangle covered by intersection with the other.
    pub fn overlap_ratio(self, other: Self) -> f64 {
        let inter = self.clipped_to(other).pixel_area() as f64;
        let denom = self.pixel_area().min(other.pixel_area()) as f64;
        if inter <= 0.0 || denom <= 0.0 {
            0.0
        } else {
            inter / denom
        }
    }
}

/// One display. Model coordinates run `0..=1000` across its area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screen {
    pub area: Area,
    /// Counted from 1, left to right.
    pub number: usize,
    pub count: usize,
}

impl Screen {
    /// Columns and rows of the coarse grayscale motion-detection glance frame.
    pub const GLANCE: (i32, i32) = (128, 72);
    /// Marker value in a glance frame indicating assistant-drawn overlay pixels.
    pub const UNSEEN: u8 = 255;

    pub fn to_pixels(self, x: f64, y: f64) -> (i32, i32) {
        let along = |value: f64, start: i32, size: i32| {
            let safe = size.max(1);
            let offset = (value.clamp(0.0, 1000.0) / 1000.0 * f64::from(safe)).round() as i32;
            start + offset.min(safe - 1)
        };
        (
            along(x, self.area.left, self.area.width),
            along(y, self.area.top, self.area.height),
        )
    }

    pub fn to_model(self, (x, y): (i32, i32)) -> (i32, i32) {
        let along = |value: i32, start: i32, size: i32| {
            (f64::from(value - start) / f64::from(size.max(1)) * 1000.0).round() as i32
        };
        (
            along(x, self.area.left, self.area.width),
            along(y, self.area.top, self.area.height),
        )
    }

    /// Return a `width x height` crop clamped inside this screen around `center`.
    pub fn piece_around(self, (x, y): (i32, i32), (width, height): (i32, i32)) -> Area {
        let whole = self.area;
        let (width, height) = (width.min(whole.width), height.min(whole.height));
        let within = |middle: i32, size: i32, start: i32, whole: i32| {
            (middle - size / 2).clamp(start, start + whole - size)
        };
        Area {
            left: within(x, width, whole.left, whole.width),
            top: within(y, height, whole.top, whole.height),
            width,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_geometry_handles_overlap_clamp_and_iou() {
        let a = Area::from_edges(100, 100, 300, 200);
        let b = Area::from_edges(200, 100, 400, 200);
        assert_eq!(a.center(), (200, 150));
        assert!(a.overlaps(b));
        assert!(a.contains((100, 100)));
        assert!(!a.contains((300, 200)));
        assert!((a.iou(b) - (1.0 / 3.0)).abs() < 1e-9);
        assert!((a.overlap_ratio(b) - 0.5).abs() < 1e-9);

        let far = Area::from_edges(900, 900, 1000, 1000);
        assert!(!a.overlaps(far));
        assert_eq!(a.iou(far), 0.0);
        assert!(a.clamp_to(far).is_empty());
        assert_eq!(a.clamp_to(far).width, 0);
    }

    #[test]
    fn screen_converts_between_model_and_pixel_coordinates() {
        let screen = Screen {
            area: Area {
                left: 1920,
                top: 0,
                width: 1000,
                height: 500,
            },
            number: 2,
            count: 2,
        };
        assert_eq!(screen.to_pixels(500.0, 500.0), (2420, 250));
        assert_eq!(screen.to_pixels(1200.0, -20.0), (2919, 0));
        assert_eq!(screen.to_model((2420, 250)), (500, 500));
        assert_eq!(
            screen.piece_around((1920, 0), (200, 100)),
            Area {
                left: 1920,
                top: 0,
                width: 200,
                height: 100
            }
        );
    }
}
