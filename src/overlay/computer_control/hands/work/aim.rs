//! Finding what a step works on: by `#id`, name, semantic meaning, grounder, or point.
//! Refuses fuzzy/reworded matches against previously rejected targets and passes
//! owner, goal, and rejection provenance into Decision 2 queries.

mod seen;

use std::time::{Duration, Instant};

use sgt_control_core::eyes_shared::{
    Again, Finding, One, Spot, is_same_name, is_titled_prefix, plain,
};
use sgt_control_core::hands_shared::{
    MeaningQuery, TargetCandidate, could_be, is_one_of_several, is_rejected_target,
    is_stale_against, judged, means_the_same, same_thing,
};
use sgt_control_core::steps::Target;
use sgt_control_core::types::{Control, ControlSummary, RejectedTarget, ResolvedTargetInfo};

use super::{LOOK_AGAIN, Run, window_title};
use crate::overlay::computer_control::eyes::{front as win_front, screen_glance};
use crate::overlay::computer_control::grounder::Search;
use crate::overlay::computer_control::hands::Trouble;
use crate::win_raii::lock_unpoisoned;

pub(super) use sgt_control_core::hands_shared::renamed;

/// A named target may still be on its way after the step before it.
const APPEARS_WITHIN: Duration = Duration::from_millis(2500);
const APPEARS_WITHIN_WITH_PLACE: Duration = Duration::from_millis(900);
/// Nothing has that name by now: maybe it is called something else.
const RESCUE_AFTER: Duration = Duration::from_millis(600);
/// In thousandths of the screen.
const RIGHT_THERE: f64 = 15.0;
const FAR: f64 = 150.0;

#[derive(Clone, Debug)]
pub(super) struct ResolvedSpot {
    pub spot: Spot,
    pub method: &'static str,
    pub model_point: Option<(f32, f32)>,
}

impl ResolvedSpot {
    pub(super) fn new(spot: Spot, method: &'static str, model_point: Option<(f32, f32)>) -> Self {
        Self {
            spot,
            method,
            model_point,
        }
    }
}

/// What is known already about other names than the one looked for.
#[derive(Default)]
pub(super) struct Rescue {
    /// What was on the screen when a rescue was last tried.
    names: Vec<String>,
    /// Similar names that mean something else.
    others: Vec<String>,
}

impl Run<'_> {
    pub(super) fn target_info(&self, resolved: &ResolvedSpot) -> ResolvedTargetInfo {
        let model_point = resolved.model_point.or_else(|| {
            let (mx, my) = self.screen.to_model(resolved.spot.area.center());
            Some((mx as f32, my as f32))
        });
        ResolvedTargetInfo {
            name: resolved.spot.name.clone(),
            kind: resolved.spot.kind.clone(),
            owner: resolved.spot.owner.clone(),
            mark: resolved.spot.mark.clone(),
            href: resolved.spot.href.clone(),
            area: (!resolved.spot.area.is_empty()).then_some(resolved.spot.area),
            method: resolved.method.to_string(),
            model_point,
        }
    }

    pub(super) fn is_spot_rejected(&self, spot: &Spot, model_point: Option<(f32, f32)>) -> bool {
        check_target_allowed(
            self.current_url.as_deref(),
            spot,
            model_point,
            &self.rejected_targets,
        )
        .is_err()
    }

    pub(super) fn judged<T: Send + 'static>(
        &self,
        within: Duration,
        ask: impl FnOnce(&sgt_control_core::judge::Judge) -> anyhow::Result<T> + Send + 'static,
    ) -> Result<Option<T>, Trouble> {
        judged(
            &self.worker.judge,
            within,
            || Ok(self.reins().check()?),
            ask,
        )
    }

    /// The control `#id` as the model was shown it, provided that it agrees
    /// with any name or point that came with it.
    pub(super) fn listed(&self, target: &Target) -> Result<Option<ControlSummary>, Trouble> {
        let shown = lock_unpoisoned(&self.worker.shown);
        let current = shown
            .as_ref()
            .filter(|s| !self.moved_on && s.screen == self.screen);
        let Some(id) = target.id else {
            return Ok(current.and_then(|s| {
                s.controls
                    .iter()
                    .find(|known| is_one_of_several(target, known, self.screen))
                    .cloned()
            }));
        };
        let front = win_front().map(|w| (w.handle_raw(), w.reference()));
        current
            .and_then(|s| s.indexed(target, front))
            .cloned()
            .map(Some)
            .ok_or_else(|| stale_id(id))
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
        sgt_control_core::trace_event!("event=id_moved id={}", known.id);
        match self.eyes.again(self.screen, known) {
            Again::Here(spot) => Ok(Some(spot)),
            Again::Gone => Err(is_gone(known)),
            Again::Unknown => Ok(None),
        }
    }

    /// Find the target by indexed `#id`, by name, or by its place in the
    /// picture while that part of the picture is still true.
    pub(super) fn locate(&self, target: &Target) -> Result<Spot, Trouble> {
        self.locate_resolved(target).map(|r| r.spot)
    }

    pub(super) fn locate_resolved(&self, target: &Target) -> Result<ResolvedSpot, Trouble> {
        let resolved = self.locate_resolved_raw(target)?;
        let model_pt = resolved.model_point.or_else(|| {
            let (mx, my) = self.screen.to_model(resolved.spot.area.center());
            Some((mx as f32, my as f32))
        });
        check_target_allowed(
            self.current_url.as_deref(),
            &resolved.spot,
            model_pt,
            &self.rejected_targets,
        )?;
        Ok(resolved)
    }

    fn locate_resolved_raw(&self, target: &Target) -> Result<ResolvedSpot, Trouble> {
        let model_pt = target.point.map(|(x, y)| (x as f32, y as f32));
        if target.is_it() && target.id.is_none() {
            return Ok(ResolvedSpot::new(self.it_now()?, "batch_item", model_pt));
        }
        let listed = self.listed(target)?;
        if let Some(known) = &listed
            && let Some(mut spot) = self.still_there(known)?
        {
            if spot.owner.is_none() {
                spot.owner.clone_from(&known.owner);
            }
            if spot.href.is_none() {
                spot.href.clone_from(&known.href);
            }
            sgt_control_core::trace_event!(
                "event=target method=indexed_id role={}",
                spot.kind.replace(' ', "_")
            );
            return Ok(ResolvedSpot::new(spot, "id", model_pt));
        }
        if let Some(id) = target.id {
            return Err(stale_id(id));
        }
        // An unnumbered target may still be found by its name.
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
            if let Some(resolved) = self.by_name(target, name, point, patience, &mut rescue)? {
                return Ok(resolved);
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
            if let Some(spot) = self.in_open_list(target, search)?
                && !self.is_spot_rejected(&spot, model_pt)
            {
                sgt_control_core::trace_event!("event=target method=list");
                return Ok(ResolvedSpot::new(spot, "list", model_pt));
            }
            if point.is_none()
                && !self.after_prior_step
                && !self.is_optional
                && let Some(spot) = self.by_look(target, search)?
                && !self.is_spot_rejected(&spot, model_pt)
            {
                return Ok(ResolvedSpot::new(spot, "grounder", model_pt));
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
    ) -> Result<Option<ResolvedSpot>, Trouble> {
        let started = Instant::now();
        let model_pt = target.point.map(|(x, y)| (x as f32, y as f32));
        loop {
            match self.eyes.find(self.screen, name, point) {
                Finding::Found(spot) => {
                    let is_fuzzy = !is_same_name(name, &spot.name);
                    if is_fuzzy && self.is_spot_rejected(&spot, model_pt) {
                        rescue.others.push(spot.name.clone());
                    } else if !self.is_elsewhere(target, &spot)
                        && !self.is_another(name, point, &spot, rescue)?
                    {
                        sgt_control_core::trace_event!(
                            "event=target method=accessibility role={}",
                            spot.kind.replace(' ', "_")
                        );
                        return Ok(Some(ResolvedSpot::new(spot, "accessibility", model_pt)));
                    }
                }
                Finding::Several(one, places) => {
                    if let Some(spot) = self.right_there(target, name) {
                        sgt_control_core::trace_event!("event=target method=disambiguated");
                        return Ok(Some(ResolvedSpot::new(spot, "disambiguated", model_pt)));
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
                && !self.is_spot_rejected(&spot, model_pt)
            {
                sgt_control_core::trace_event!("event=target method=ocr");
                return Ok(Some(ResolvedSpot::new(spot, "ocr", model_pt)));
            }
            let is_over = started.elapsed() >= patience;
            if point.is_none()
                && (is_over || started.elapsed() >= RESCUE_AFTER)
                && let Some(spot) = self.rescue(name, rescue)?
            {
                sgt_control_core::trace_event!("event=target method=alternate_name");
                return Ok(Some(ResolvedSpot::new(spot, "alternate_name", model_pt)));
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
        let max_distance = if is_titled_item(&spot.kind) && is_titled_prefix(&found, &wanted) {
            FAR * 2.0
        } else {
            FAR
        };
        self.distance(spot, place) > max_distance
    }

    pub(super) fn is_another(
        &self,
        name: &str,
        place: Option<(i32, i32)>,
        spot: &Spot,
        rescue: &mut Rescue,
    ) -> Result<bool, Trouble> {
        if is_same_name(name, &spot.name)
            || (is_titled_item(&spot.kind) && is_titled_prefix(&plain(&spot.name), &plain(name)))
        {
            return Ok(false);
        }
        if rescue.others.contains(&spot.name) {
            return Ok(true);
        }
        let is_there = place.is_none_or(|place| spot.area.with_margin().contains(place));
        let query = MeaningQuery {
            window_title: &window_title(),
            name,
            owner: spot.owner.as_deref(),
            goal: Some(&self.goal),
            rejected: &self.rejected_targets,
        };
        let is_another = !means_the_same(&self.worker.judge, &query, spot, is_there, || {
            Ok(self.reins().check()?)
        })?;
        if is_another {
            rescue.others.push(spot.name.clone());
        }
        Ok(is_another)
    }

    pub(super) fn could_be_target(&self, name: &str, there: &Control) -> Result<bool, Trouble> {
        let query = MeaningQuery {
            window_title: &window_title(),
            name,
            owner: there.owner.as_deref(),
            goal: Some(&self.goal),
            rejected: &self.rejected_targets,
        };
        could_be(&self.worker.judge, &query, there, || {
            Ok(self.reins().check()?)
        })
    }

    pub(super) fn distance(&self, spot: &Spot, (x, y): (f64, f64)) -> f64 {
        let (there_x, there_y) = self.screen.to_model(spot.area.center());
        (f64::from(there_x) - x).hypot(f64::from(there_y) - y)
    }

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
        let (Some(shown), Ok(now)) = (shown, screen_glance(self.screen)) else {
            return false;
        };
        let active = win_front();
        is_stale_against(
            shown.front_hwnd.map(|h| h as u64),
            active.as_ref().map(|w| w.handle_raw() as u64),
            shown.front_title.as_deref(),
            active.as_ref().map(|window| window.title.as_str()),
            &shown.glance,
            &now,
            place,
        )
    }

    fn rescue(&self, name: &str, rescue: &mut Rescue) -> Result<Option<Spot>, Trouble> {
        let spots: Vec<Spot> = self
            .eyes
            .choices(self.screen)
            .into_iter()
            .filter(|spot| !self.is_spot_rejected(spot, None))
            .collect();
        let names: Vec<String> = spots.iter().map(|spot| spot.name.clone()).collect();
        if names.is_empty() || names == rescue.names {
            return Ok(None);
        }
        rescue.names.clone_from(&names);
        let query = MeaningQuery {
            window_title: &window_title(),
            name,
            owner: None,
            goal: Some(&self.goal),
            rejected: &self.rejected_targets,
        };
        let at = same_thing(&self.worker.judge, &query, &names, || {
            Ok(self.reins().check()?)
        })?;
        Ok(at
            .and_then(|at| spots.into_iter().nth(at))
            .filter(|spot| !rescue.others.contains(&spot.name)))
    }
}

pub(super) fn stale_id(id: usize) -> Trouble {
    sgt_control_core::trace_event!("event=id_mismatch id={id}");
    Trouble::Problem(
        "stale_target",
        format!(
            "Control #{id} is missing, changed or conflicts with the supplied name or position. Use the current view to identify the target again."
        ),
    )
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

/// Refuses any resolved spot matching `rejected` on the current URL before input is sent.
pub(super) fn check_target_allowed(
    current_url: Option<&str>,
    spot: &Spot,
    model_point: Option<(f32, f32)>,
    rejected: &[RejectedTarget],
) -> Result<(), Trouble> {
    if rejected.is_empty() {
        return Ok(());
    }
    let candidate = TargetCandidate {
        name: &spot.name,
        kind: &spot.kind,
        owner: spot.owner.as_deref(),
        mark: spot.mark.as_deref(),
        href: spot.href.as_deref(),
        area: (!spot.area.is_empty()).then_some(spot.area),
        model_point,
    };
    if is_rejected_target(current_url, &candidate, rejected) {
        return Err(Trouble::Problem(
            "wrong_target",
            format!(
                "refused {:?}: this control or spot already led to the wrong destination on this page",
                spot.name
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgt_control_core::types::Area;

    #[test]
    fn central_target_check_refuses_rejected_href_and_allows_other_target() {
        let rejected = vec![RejectedTarget {
            from_url: Some("https://example.test/list".into()),
            resolved_name: "Item".into(),
            resolved_kind: "link".into(),
            mark: Some("m1".into()),
            dest_url: Some("https://example.test/wrong".into()),
            area: Some(Area {
                left: 10,
                top: 20,
                width: 40,
                height: 20,
            }),
            reason: "detour".into(),
            ..RejectedTarget::default()
        }];
        let bad = Spot {
            name: "Alias".into(),
            kind: "link".into(),
            mark: Some("m2".into()),
            href: Some("https://example.test/wrong".into()),
            area: Area {
                left: 10,
                top: 20,
                width: 40,
                height: 20,
            },
            ..Spot::default()
        };
        assert!(
            check_target_allowed(Some("https://example.test/list"), &bad, None, &rejected).is_err()
        );
        let good = Spot {
            name: "Other".into(),
            kind: "link".into(),
            mark: Some("m3".into()),
            href: Some("https://example.test/right".into()),
            area: Area {
                left: 10,
                top: 20,
                width: 40,
                height: 20,
            },
            ..Spot::default()
        };
        assert!(
            check_target_allowed(Some("https://example.test/list"), &good, None, &rejected).is_ok()
        );
    }
}
