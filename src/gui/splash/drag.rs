//! Drag-vs-click tracking and clamped window translation for the splash overlay.

use super::placement::{Area, Placement};

const MIN_DRAG_THRESHOLD: i32 = 4;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DragTracker {
    pressed_at: Option<(i32, i32)>,
    current: Option<(i32, i32)>,
    active: bool,
    threshold: (i32, i32),
}

impl DragTracker {
    pub(super) fn begin(&mut self, point: (i32, i32), threshold: (i32, i32)) {
        self.pressed_at = Some(point);
        self.current = Some(point);
        self.active = false;
        self.threshold = (
            threshold.0.max(MIN_DRAG_THRESHOLD),
            threshold.1.max(MIN_DRAG_THRESHOLD),
        );
    }

    pub(super) fn move_to(&mut self, point: (i32, i32)) -> bool {
        if let Some((x0, y0)) = self.pressed_at {
            self.current = Some(point);
            if (point.0 - x0).abs() >= self.threshold.0 || (point.1 - y0).abs() >= self.threshold.1
            {
                self.active = true;
            }
        }
        self.active
    }

    /// Ends the press and returns whether it became a drag (suppressing click dismissal).
    pub(super) fn finish(&mut self) -> bool {
        let was_active = self.active;
        self.cancel();
        was_active
    }

    pub(super) fn cancel(&mut self) {
        self.pressed_at = None;
        self.current = None;
        self.active = false;
    }

    pub(super) fn is_pressed(&self) -> bool {
        self.pressed_at.is_some()
    }

    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    pub(super) fn anchor_and_current(&self) -> Option<((i32, i32), (i32, i32))> {
        if !self.active {
            return None;
        }
        Some((self.pressed_at?, self.current?))
    }
}

pub(super) fn dragged_window(
    start_window: Area,
    start_cursor: (i32, i32),
    current_cursor: (i32, i32),
    placement: &Placement,
) -> Area {
    let dx = current_cursor.0 - start_cursor.0;
    let dy = current_cursor.1 - start_cursor.1;
    placement.clamp_window(Area {
        x: start_window.x.saturating_add(dx),
        y: start_window.y.saturating_add(dy),
        ..start_window
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area { x, y, w, h }
    }

    #[test]
    fn sub_threshold_jitter_stays_a_click() {
        let mut tracker = DragTracker::default();
        tracker.begin((100, 100), (2, 2));
        assert!(tracker.is_pressed());
        assert!(!tracker.is_active());
        assert!(!tracker.move_to((103, 97)));
        assert_eq!(tracker.anchor_and_current(), None);
        assert!(!tracker.finish());
        assert!(!tracker.is_pressed());
    }

    #[test]
    fn crossing_threshold_activates_drag_and_suppresses_click() {
        let mut tracker = DragTracker::default();
        tracker.begin((100, 100), (4, 6));
        assert!(!tracker.move_to((103, 105)));
        assert!(tracker.move_to((104, 105)));
        assert_eq!(tracker.anchor_and_current(), Some(((100, 100), (104, 105))));
        assert!(tracker.move_to((150, 120)));
        assert_eq!(tracker.anchor_and_current(), Some(((100, 100), (150, 120))));
        assert!(tracker.finish());
        assert!(!tracker.is_pressed());
        assert!(!tracker.is_active());
    }

    #[test]
    fn cancel_clears_active_drag_cleanly() {
        let mut tracker = DragTracker::default();
        tracker.begin((50, 50), (4, 4));
        assert!(tracker.move_to((70, 50)));
        tracker.cancel();
        assert!(!tracker.is_pressed());
        assert!(!tracker.is_active());
        assert_eq!(tracker.anchor_and_current(), None);
    }

    #[test]
    fn dragged_window_translates_without_drift_and_clamps_to_monitor() {
        let monitor = area(0, 0, 1920, 1080);
        let start = area(460, 156, 1000, 720);
        let placement = Placement::new(monitor, start);
        assert_eq!(
            dragged_window(start, (500, 300), (540, 280), &placement),
            area(500, 136, 1000, 720)
        );
        assert_eq!(
            dragged_window(start, (500, 300), (-500, -500), &placement),
            area(0, 0, 1000, 720)
        );
        assert_eq!(
            dragged_window(start, (500, 300), (2000, 1500), &placement),
            area(920, 360, 1000, 720)
        );
    }
}
