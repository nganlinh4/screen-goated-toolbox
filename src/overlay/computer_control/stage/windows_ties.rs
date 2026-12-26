//! Windows UIA tie tracking reusing `sgt_control_core::stage_shared::ties`.

use std::collections::HashMap;
use std::time::Instant;

use sgt_control_core::stage_shared::{Frame, Loss, Next, TieAction as News, in_page};

use super::board;
use crate::overlay::computer_control::eyes::{Area, Eyes, Finding, Place, Screen, Tie, plain};
use crate::overlay::computer_control::orb;

pub(super) use sgt_control_core::stage_shared::HAND;

pub(super) struct About {
    pub area: Area,
    pub name: Option<String>,
    pub screen: Screen,
    pub until: Option<Instant>,
}

struct Followed {
    about: About,
    tie: Tie,
    start: (i32, i32),
    last: Place,
    last_seen: (i32, i32),
    lost: Option<Loss>,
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
            sgt_control_core::trace_event!(
                "event=drawing_lost can_come_back={}",
                self.can_come_back()
            );
            self.lost = Some(Loss::start(now));
        }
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

    pub(super) fn remove_marks(&mut self) {
        self.followed.retain(|id, _| board::shows(id));
    }

    pub(super) fn follow(&mut self, eyes: &Eyes) -> Vec<Lost> {
        let now = Instant::now();
        let (scale, origin) = orb::page_frame();
        let frame = Frame::new(scale, origin);
        let (mut moves, mut lost) = (Vec::new(), Vec::new());
        self.followed.retain(|id, followed| {
            let is_over = followed.about.until.is_some_and(|until| now >= until);
            if is_over || (id != HAND && !board::shows(id)) {
                return false;
            }
            match followed.check(eyes, now) {
                News::None => {}
                News::Move(place) => moves.push(in_page(id, place, &frame)),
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

pub(super) struct Lost {
    pub id: String,
    pub was_to_stay: bool,
}
