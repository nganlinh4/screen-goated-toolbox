//! Finding what a step works on: by name, by meaning, or by its place.

mod check;
mod meaning;
mod seen;

use std::time::{Duration, Instant};

use super::{LOOK_AGAIN, Run};
use crate::overlay::computer_control::eyes::{
    Again, ControlSummary, Finding, One, Spot, Window, front, is_same_name, is_titled_prefix, plain,
};
use crate::overlay::computer_control::grounder::Search;
use crate::overlay::computer_control::hands::Trouble;
use crate::overlay::computer_control::steps::Target;
use crate::overlay::computer_control::trace;
use crate::win_raii::lock_unpoisoned;
pub(super) use check::renamed;
use check::{by_id_agrees, is_one_of_several, is_stale_against};

/// A named target may still be on its way after the step before it.
const APPEARS_WITHIN: Duration = Duration::from_millis(2500);
const APPEARS_WITHIN_WITH_PLACE: Duration = Duration::from_millis(900);
/// Nothing has that name by now: maybe it is called something else.
const RESCUE_AFTER: Duration = Duration::from_millis(600);
/// In thousandths of the screen.
const RIGHT_THERE: f64 = 15.0;
const FAR: f64 = 150.0;

/// What is known already about other names than the one looked for.
#[derive(Default)]
pub(super) struct Rescue {
    /// What was on the screen when a rescue was last tried.
    names: Vec<String>,
    /// Similar names that mean something else.
    others: Vec<String>,
}

impl Run<'_> {
    /// The control `#id` as the model was shown it, provided that it agrees
    /// with any name or point that came with it.
    pub(super) fn listed(&self, target: &Target) -> Option<ControlSummary> {
        if self.moved_on {
            return None;
        }
        let shown = lock_unpoisoned(&self.worker.shown).clone()?;
        let Some(id) = target.id else {
            let mut controls = shown.controls.into_iter();
            return controls.find(|known| is_one_of_several(target, known, self.screen));
        };
        let known = shown.controls.into_iter().find(|known| known.id == id)?;
        let agrees = by_id_agrees(target, &known, self.screen);
        if !agrees {
            trace::event!("event=id_mismatch id={id}");
        }
        agrees.then_some(known)
    }

    /// That control, at its place or wherever it moved to. Nothing when only
    /// its name can tell. When others have the same name and it is gone, one of
    /// them must not be taken for it.
    pub(super) fn still_there(&self, known: &ControlSummary) -> Result<Option<Spot>, Trouble> {
        if !self.picture_is_stale((known.x, known.y))
            && let Some(spot) = self.eyes.listed_now(self.screen, known)
        {
            return Ok(Some(spot));
        }
        trace::event!("event=id_moved id={}", known.id);
        match self.eyes.again(self.screen, known) {
            Again::Here(spot) => Ok(Some(spot)),
            Again::Gone => Err(is_gone(known)),
            Again::Unknown => Ok(None),
        }
    }

    /// Find the target by indexed `#id`, by name, or by its place in the
    /// picture while that part of the picture is still true.
    pub(super) fn locate(&self, target: &Target) -> Result<Spot, Trouble> {
        if target.is_it() {
            return self.it_now();
        }
        let listed = self.listed(target);
        if let Some(known) = &listed
            && let Some(spot) = self.still_there(known)?
        {
            trace::event!(
                "event=target method=indexed_id role={}",
                spot.kind.replace(' ', "_")
            );
            return Ok(spot);
        }
        // It may have moved, or be gone. Its name is known in any case.
        let mut target = target.clone();
        if let (None, Some(known)) = (&target.name, &listed) {
            target.name = Some(known.name.clone());
        }
        let target = &target;
        let place = target.point.filter(|_| !self.moved_on);
        let point = place.map(|(x, y)| self.screen.to_pixels(x, y));
        let mut rescue = Rescue::default();
        if let Some(name) = &target.name {
            let patience = match point {
                Some(_) if self.after_prior_step => APPEARS_WITHIN_WITH_PLACE,
                Some(_) => Duration::ZERO,
                None if listed.is_some() || self.is_optional => APPEARS_WITHIN_WITH_PLACE,
                None => APPEARS_WITHIN,
            };
            if let Some(spot) = self.by_name(target, name, point, patience, &mut rescue)? {
                return Ok(spot);
            }
        }
        if let (Some(known), None) = (&listed, target.point) {
            return Err(is_gone(known));
        }
        let search = target
            .name
            .as_deref()
            .map(|name| Search::new(self.screen, name));
        if let Some(search) = &search {
            if let Some(spot) = self.in_open_list(target, search)? {
                trace::event!("event=target method=list");
                return Ok(spot);
            }
            if point.is_none()
                && !self.after_prior_step
                && !self.is_optional
                && let Some(spot) = self.by_look(target, search)?
            {
                return Ok(spot);
            }
        }
        let (Some(point), Some((x, y))) = (point, place) else {
            return Err(is_missing(target, &rescue));
        };
        if self.picture_is_stale((x as i32, y as i32)) {
            return Err(is_outdated(target));
        }
        self.by_place(target, search.as_ref(), point)
    }

    /// The control of this pass, wherever it is by now.
    fn it_now(&self) -> Result<Spot, Trouble> {
        let one = self.it.as_ref();
        one.and_then(|one| self.eyes.still(self.screen, one))
            .ok_or_else(|| {
                let label = one.map_or_else(String::new, One::label);
                Trouble::Problem("target_missing", format!("{label:?} is not there any more"))
            })
    }

    /// Wait up to `patience` for something with that name, or words like it, or
    /// the same thing under another name.
    fn by_name(
        &self,
        target: &Target,
        name: &str,
        point: Option<(i32, i32)>,
        patience: Duration,
        rescue: &mut Rescue,
    ) -> Result<Option<Spot>, Trouble> {
        let started = Instant::now();
        loop {
            match self.eyes.find(self.screen, name, point) {
                Finding::Found(spot) => {
                    if !self.is_elsewhere(target, &spot)
                        && !self.is_another(name, point, &spot, rescue)?
                    {
                        trace::event!(
                            "event=target method=accessibility role={}",
                            spot.kind.replace(' ', "_")
                        );
                        return Ok(Some(spot));
                    }
                }
                Finding::Several(one, places) => {
                    if let Some(spot) = self.right_there(target, name) {
                        trace::event!("event=target method=disambiguated");
                        return Ok(Some(spot));
                    }
                    if !self.is_another(name, point, &one, rescue)? {
                        return Err(Trouble::Problem(
                            "ambiguous_name",
                            format!(
                                "several controls are called {name:?}; add x and y of the right one: {places}"
                            ),
                        ));
                    }
                }
                Finding::Missing => {}
            }
            // Some dropdowns and buttons only draw their words.
            if let Some(spot) = self.eyes.reads_exactly(name, point)
                && !self.is_elsewhere(target, &spot)
            {
                trace::event!("event=target method=ocr");
                return Ok(Some(spot));
            }
            let is_over = started.elapsed() >= patience;
            if point.is_none()
                && (is_over || started.elapsed() >= RESCUE_AFTER)
                && let Some(spot) = self.rescue(name, rescue)?
            {
                trace::event!("event=target method=alternate_name");
                return Ok(Some(spot));
            }
            if is_over {
                return Ok(None);
            }
            self.reins().pause(LOOK_AGAIN)?;
        }
    }

    /// Reject weak name matches far from the intended position.
    fn is_elsewhere(&self, target: &Target, spot: &Spot) -> bool {
        let (Some(name), Some(place)) = (&target.name, target.point) else {
            return false;
        };
        if spot.is_written {
            // Coarse model points on wide monitors can drift 80-150 units from
            // canvas/game text; accept OCR hits within a generous neighborhood.
            // The same word farther off is some other text.
            return self.distance(spot, place) > FAR * 1.5;
        }
        let (wanted, found) = (plain(name), plain(&spot.name));
        if wanted == found {
            return false;
        }
        let max_distance = if is_titled_item(spot.kind) && is_titled_prefix(&found, &wanted) {
            FAR * 2.0
        } else {
            FAR
        };
        self.distance(spot, place) > max_distance
    }

    /// The closest name can still identify a different command.
    pub(super) fn is_another(
        &self,
        name: &str,
        place: Option<(i32, i32)>,
        spot: &Spot,
        rescue: &mut Rescue,
    ) -> Result<bool, Trouble> {
        if is_same_name(name, &spot.name)
            || (is_titled_item(spot.kind) && is_titled_prefix(&plain(&spot.name), &plain(name)))
        {
            return Ok(false);
        }
        if rescue.others.contains(&spot.name) {
            return Ok(true);
        }
        let is_there = place.is_none_or(|place| spot.area.with_margin().contains(place));
        let is_another = !self.means_the_same(name, spot, is_there)?;
        if is_another {
            rescue.others.push(spot.name.clone());
        }
        Ok(is_another)
    }

    pub(super) fn distance(&self, spot: &Spot, (x, y): (f64, f64)) -> f64 {
        let (there_x, there_y) = self.screen.to_model(spot.area.center());
        (f64::from(there_x) - x).hypot(f64::from(there_y) - y)
    }

    /// The screen moved on since the place was given, but one of several equal
    /// names lies exactly there.
    fn right_there(&self, target: &Target, name: &str) -> Option<Spot> {
        let (x, y) = target.point?;
        let point = self.screen.to_pixels(x, y);
        let Finding::Found(spot) = self.eyes.find(self.screen, name, Some(point)) else {
            return None;
        };
        (self.distance(&spot, (x, y)) <= RIGHT_THERE).then_some(spot)
    }

    fn picture_is_stale(&self, place: (i32, i32)) -> bool {
        let shown = lock_unpoisoned(&self.worker.shown).clone();
        let (Some(shown), Ok(now)) = (shown, self.screen.glance()) else {
            return false;
        };
        let active = front();
        is_stale_against(
            shown.front_hwnd,
            active.as_ref().map(Window::handle_raw),
            shown.front_title.as_deref(),
            active.as_ref().map(|window| window.title.as_str()),
            &shown.glance,
            &now,
            place,
        )
    }

    /// The same control under a different name.
    fn rescue(&self, name: &str, rescue: &mut Rescue) -> Result<Option<Spot>, Trouble> {
        let spots = self.eyes.choices(self.screen);
        let names: Vec<String> = spots.iter().map(|spot| spot.name.clone()).collect();
        if names.is_empty() || names == rescue.names {
            return Ok(None);
        }
        rescue.names.clone_from(&names);
        let at = self.same_thing(name, &names)?;
        Ok(at
            .and_then(|at| spots.into_iter().nth(at))
            .filter(|spot| !rescue.others.contains(&spot.name)))
    }
}

fn is_missing(target: &Target, rescue: &Rescue) -> Trouble {
    let label = target.label();
    let similar = rescue.others.first().map_or_else(String::new, |other| {
        format!("; there is only {other:?}, which is something else")
    });
    Trouble::Problem(
        "target_missing",
        match target.name {
            Some(_) => format!("nothing called {label} is on the screen now{similar}"),
            None => {
                format!("something new opened, so {label} means nothing now; see the new picture")
            }
        },
    )
}

fn is_gone(known: &ControlSummary) -> Trouble {
    Trouble::Problem(
        "target_missing",
        format!(
            "#{} was the {} {:?} when you saw it, and that is not there any more; see the new \
             picture and its new numbers",
            known.id, known.kind, known.name
        ),
    )
}

fn is_outdated(target: &Target) -> Trouble {
    let label = target.label();
    Trouble::Problem(
        "stale_picture",
        match target.name {
            Some(_) => format!("nothing called {label} is on the screen now; see the new picture"),
            None => format!("the screen changed where {label} was; use the new picture"),
        },
    )
}

fn is_titled_item(kind: &str) -> bool {
    matches!(kind, "link" | "list item" | "tree item" | "tab" | "row")
}
