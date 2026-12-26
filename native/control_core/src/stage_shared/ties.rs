//! Keeps drawings attached to what they are about. That may move, hide, or be
//! built anew by its app, which leaves the old one dead.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::frame::Frame;
use crate::eyes_shared::Place;

/// The ring around what the hands are about to touch; the board has none of it.
pub const HAND: &str = "hand";
/// An app that rebuilds a part of its window has it back this soon.
pub const COMES_BACK_WITHIN: Duration = Duration::from_secs(3);
/// Minimum interval between repeated searches for a lost tied element.
pub const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// Tracks when a tied UI target went missing and last re-search timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loss {
    pub since: Instant,
    pub looked: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Wait,
    Look,
    GiveUp,
}

impl Loss {
    pub fn start(now: Instant) -> Self {
        Self {
            since: now,
            looked: now,
        }
    }

    pub fn next(&self, now: Instant, can_come_back: bool) -> Next {
        if !can_come_back || now.duration_since(self.since) >= COMES_BACK_WITHIN {
            Next::GiveUp
        } else if now.duration_since(self.looked) >= LOOK_AGAIN {
            Next::Look
        } else {
            Next::Wait
        }
    }
}

/// High-level transition produced when polling one tied overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TieAction {
    None,
    Move(Place),
    Gone,
}

/// Encode a tie [`Place`] delta in logical overlay page coordinates.
pub fn in_page(id: &str, place: Place, frame: &Frame) -> Value {
    match place {
        Place::Seen(dx, dy) => json!({
            "id": id,
            "seen": true,
            "dx": f64::from(dx) / frame.scale,
            "dy": f64::from(dy) / frame.scale,
        }),
        Place::Hidden | Place::Gone => json!({ "id": id, "seen": false }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_place_is_looked_for_a_while_and_then_given_up() {
        let since = Instant::now();
        let loss = Loss::start(since);
        let after = |millis| since + Duration::from_millis(millis);
        assert_eq!(loss.next(after(80), true), Next::Wait);
        assert_eq!(loss.next(after(600), true), Next::Look);
        assert_eq!(loss.next(after(3100), true), Next::GiveUp);
        assert_eq!(loss.next(after(80), false), Next::GiveUp);
    }

    #[test]
    fn encodes_seen_and_hidden_deltas_in_page_space() {
        let frame = Frame::new(2.0, (0, 0));
        assert_eq!(
            in_page("mark1", Place::Seen(40, -10), &frame),
            json!({ "id": "mark1", "seen": true, "dx": 20.0, "dy": -5.0 })
        );
        assert_eq!(
            in_page("mark1", Place::Hidden, &frame),
            json!({ "id": "mark1", "seen": false })
        );
    }
}
