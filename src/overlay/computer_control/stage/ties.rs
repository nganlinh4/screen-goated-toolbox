//! Keeps drawings attached to what they are about. That may move, hide, or be
//! built anew by its app, which leaves the old one dead.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::board;
use super::frame::Frame;
use crate::overlay::computer_control::eyes::{Area, Eyes, Finding, Place, Screen, Tie, plain};
use crate::overlay::computer_control::trace;

/// The ring around what the hands are about to touch; the board has none of it.
pub(super) const HAND: &str = "hand";
/// An app that rebuilds a part of its window has it back this soon.
const COMES_BACK_WITHIN: Duration = Duration::from_secs(3);
const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// What a drawing is tied to.
pub(super) struct About {
    pub area: Area,
    /// What to look for once it was built anew.
    pub name: Option<String>,
    pub screen: Screen,
    /// When the drawing leaves by itself.
    pub until: Option<Instant>,
}

struct Followed {
    about: About,
    tie: Tie,
    /// Where the tie was made, seen from where the drawing was made.
    start: (i32, i32),
    last: Place,
    last_seen: (i32, i32),
    lost: Option<Loss>,
}

struct Loss {
    since: Instant,
    looked: Instant,
}

#[derive(Debug, PartialEq)]
enum Next {
    Wait,
    Look,
    GiveUp,
}

impl Loss {
    fn next(&self, now: Instant, can_come_back: bool) -> Next {
        if !can_come_back || now.duration_since(self.since) >= COMES_BACK_WITHIN {
            Next::GiveUp
        } else if now.duration_since(self.looked) >= LOOK_AGAIN {
            Next::Look
        } else {
            Next::Wait
        }
    }
}

/// What came of looking after one drawing.
enum News {
    None,
    Move(Place),
    /// What the drawing was about is gone for good.
    Gone,
}

impl Followed {
    fn check(&mut self, eyes: &Eyes, now: Instant) -> News {
        let place = match &self.lost {
            None => self.offset(self.tie.place()),
            Some(loss) => match loss.next(now, self.can_come_back()) {
                Next::Wait => return News::None,
                Next::GiveUp => return News::Gone,
                Next::Look => self.look_again(eyes, now),
            },
        };
        if place == Place::Gone && self.lost.is_none() {
            trace::event!("event=drawing_lost can_come_back={}", self.can_come_back());
            self.lost = Some(Loss {
                since: now,
                looked: now,
            });
        }
        // The page knows out of sight; whether it is for good is found out here.
        let place = if place == Place::Gone {
            Place::Hidden
        } else {
            place
        };
        if place == self.last {
            return News::None;
        }
        self.last = place;
        if let Place::Seen(dx, dy) = place {
            self.last_seen = (dx, dy);
        }
        News::Move(place)
    }

    fn can_come_back(&self) -> bool {
        let name = self.about.name.as_deref().unwrap_or_default();
        !plain(name).is_empty() && self.tie.has_window()
    }

    fn offset(&self, place: Place) -> Place {
        match place {
            Place::Seen(dx, dy) => Place::Seen(self.start.0 + dx, self.start.1 + dy),
            other => other,
        }
    }

    /// Find what the drawing was about by its name, in the same window.
    fn look_again(&mut self, eyes: &Eyes, now: Instant) -> Place {
        if let Some(loss) = &mut self.lost {
            loss.looked = now;
        }
        let Some(name) = &self.about.name else {
            return Place::Gone;
        };
        let (x, y) = self.about.area.center();
        let last_seen = (x + self.last_seen.0, y + self.last_seen.1);
        let Finding::Found(spot) = eyes.find(self.about.screen, name, Some(last_seen)) else {
            return Place::Gone;
        };
        let Some(tie) = eyes.tie(spot.area.center()) else {
            return Place::Gone;
        };
        if plain(&spot.name) != plain(name) || !tie.is_in_window_of(&self.tie) {
            return Place::Gone;
        }
        self.tie = tie;
        self.start = (
            spot.area.left - self.about.area.left,
            spot.area.top - self.about.area.top,
        );
        self.lost = None;
        self.offset(Place::Seen(0, 0))
    }
}

#[derive(Default)]
pub(super) struct Ties {
    followed: HashMap<String, Followed>,
}

impl Ties {
    pub(super) fn is_empty(&self) -> bool {
        self.followed.is_empty()
    }

    pub(super) fn add(&mut self, eyes: &Eyes, id: &str, about: About) {
        self.remove(id);
        if let Some(tie) = eyes.tie(about.area.center()) {
            let followed = Followed {
                about,
                tie,
                start: (0, 0),
                last: Place::Seen(0, 0),
                last_seen: (0, 0),
                lost: None,
            };
            self.followed.insert(id.to_string(), followed);
        }
    }

    pub(super) fn remove(&mut self, id: &str) {
        self.followed
            .retain(|followed, _| id != "*" && followed != id);
    }

    /// Everything but the timers leaves.
    pub(super) fn remove_marks(&mut self) {
        self.followed.retain(|id, _| board::shows(id));
    }

    /// Follow everything once; returns the drawings that lost their place.
    pub(super) fn follow(&mut self, eyes: &Eyes) -> Vec<Lost> {
        let now = Instant::now();
        let frame = Frame::now();
        let (mut moves, mut lost) = (Vec::new(), Vec::new());
        self.followed.retain(|id, followed| {
            let is_over = followed.about.until.is_some_and(|until| now >= until);
            if is_over || (id != HAND && !board::shows(id)) {
                return false;
            }
            match followed.check(eyes, now) {
                News::None => {}
                News::Move(place) => moves.push(in_page(id, place, &frame)),
                // Time goes on without the thing beside it.
                News::Gone if board::is_timer(id) => {
                    let (dx, dy) = followed.last_seen;
                    moves.push(in_page(id, Place::Seen(dx, dy), &frame));
                    return false;
                }
                News::Gone => {
                    lost.push(Lost {
                        id: id.clone(),
                        was_to_stay: followed.about.until.is_none(),
                    });
                    return false;
                }
            }
            true
        });
        if !moves.is_empty() {
            board::follow(moves);
        }
        lost
    }
}

/// A drawing whose place is gone for good.
pub(super) struct Lost {
    pub id: String,
    /// It had no end of its own, so the model counts on it.
    pub was_to_stay: bool,
}

fn in_page(id: &str, place: Place, frame: &Frame) -> Value {
    match place {
        Place::Seen(dx, dy) => json!({
            "id": id, "seen": true,
            "dx": f64::from(dx) / frame.scale, "dy": f64::from(dy) / frame.scale,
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
        let loss = Loss {
            since,
            looked: since,
        };
        let after = |millis| since + Duration::from_millis(millis);
        assert_eq!(loss.next(after(80), true), Next::Wait);
        assert_eq!(loss.next(after(600), true), Next::Look);
        assert_eq!(loss.next(after(3100), true), Next::GiveUp);
        assert_eq!(loss.next(after(80), false), Next::GiveUp);
    }
}
