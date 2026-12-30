use windows::Win32::Foundation::RECT;

// Covers the complete antialiasing band, including the outer dim transition.
const PAD: i32 = 12;

pub(super) fn local_selection(rect: RECT, origin: (i32, i32)) -> Option<RECT> {
    let (x, y) = origin;
    let rect = RECT {
        left: rect.left.min(rect.right) - x,
        top: rect.top.min(rect.bottom) - y,
        right: rect.left.max(rect.right) - x,
        bottom: rect.top.max(rect.bottom) - y,
    };
    (rect.left < rect.right && rect.top < rect.bottom).then_some(rect)
}

#[derive(Clone, Copy)]
pub(super) struct Damage {
    pub bounds: RECT,
    interior: Option<RECT>,
}

impl Damage {
    pub fn full((width, height): (i32, i32)) -> Self {
        Self {
            bounds: RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            interior: None,
        }
    }

    pub fn between(
        previous: Option<RECT>,
        current: Option<RECT>,
        size: (i32, i32),
        fading: bool,
    ) -> Option<Self> {
        let (a, b) = match (previous, current) {
            (Some(a), Some(b)) => (a, b),
            (Some(r), None) | (None, Some(r)) => (r, r),
            (None, None) => return None,
        };
        // Fading changes the whole backdrop. Shared clear pixels still
        // contain the exact original colors, regardless of backdrop alpha.
        let bounds = if fading {
            Self::full(size).bounds
        } else {
            RECT {
                left: (a.left.min(b.left) - PAD).clamp(0, size.0),
                top: (a.top.min(b.top) - PAD).clamp(0, size.1),
                right: (a.right.max(b.right) + PAD).clamp(0, size.0),
                bottom: (a.bottom.max(b.bottom) + PAD).clamp(0, size.1),
            }
        };
        if bounds.left >= bounds.right || bounds.top >= bounds.bottom {
            return None;
        }
        // Pixels well inside both selections already contain the undimmed
        // capture. Preserve that area even when the selection fills the screen.
        let shared = RECT {
            left: (a.left.max(b.left) + PAD).max(bounds.left),
            top: (a.top.max(b.top) + PAD).max(bounds.top),
            right: (a.right.min(b.right) - PAD).min(bounds.right),
            bottom: (a.bottom.min(b.bottom) - PAD).min(bounds.bottom),
        };
        let interior = (previous.is_some()
            && current.is_some()
            && shared.left < shared.right
            && shared.top < shared.bottom)
            .then_some(shared);
        Some(Self { bounds, interior })
    }

    pub fn parts(self) -> impl Iterator<Item = RECT> {
        let b = self.bounds;
        let parts = if let Some(inner) = self.interior {
            let side = RECT {
                top: inner.top,
                bottom: inner.bottom,
                ..b
            };
            [
                RECT {
                    bottom: inner.top,
                    ..b
                },
                RECT {
                    top: inner.bottom,
                    ..b
                },
                RECT {
                    right: inner.left,
                    ..side
                },
                RECT {
                    left: inner.right,
                    ..side
                },
            ]
        } else {
            [b, RECT::default(), RECT::default(), RECT::default()]
        };
        parts
            .into_iter()
            .filter(|r| r.left < r.right && r.top < r.bottom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_coordinates_are_local_to_the_virtual_desktop() {
        assert_eq!(
            local_selection(
                RECT {
                    left: -1800,
                    top: 200,
                    right: -1200,
                    bottom: 700
                },
                (-1920, 0)
            ),
            Some(RECT {
                left: 120,
                top: 200,
                right: 720,
                bottom: 700,
            })
        );
    }

    #[test]
    fn crossing_the_drag_origin_keeps_an_ordered_rectangle() {
        assert_eq!(
            local_selection(
                RECT {
                    left: 500,
                    top: 500,
                    right: 200,
                    bottom: 100
                },
                (0, 0)
            ),
            Some(RECT {
                left: 200,
                top: 100,
                right: 500,
                bottom: 500,
            })
        );
    }

    #[test]
    fn damage_restores_both_old_and_new_selection_bounds() {
        let old = RECT {
            left: 100,
            top: 100,
            right: 500,
            bottom: 400,
        };
        let new = RECT {
            left: 300,
            top: 80,
            right: 700,
            bottom: 250,
        };
        assert_eq!(
            Damage::between(Some(old), Some(new), (800, 600), false).map(|d| d.bounds),
            Some(RECT {
                left: 88,
                top: 68,
                right: 712,
                bottom: 412,
            })
        );
    }

    #[test]
    fn damage_is_clipped_to_the_virtual_desktop() {
        let edge = RECT {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        assert_eq!(
            Damage::between(Some(edge), None, (800, 600), false).map(|d| d.bounds),
            Some(edge)
        );
    }
}
