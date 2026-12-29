//! Clicking, post-resolution target vetting (Bug 3 fix), and observing effects.

use std::time::Instant;

use sgt_control_core::eyes_shared::plain;
use sgt_control_core::session::project::vet::{ResolvedTargetVetRequest, check_resolved_target};
use sgt_control_core::steps::Step;
use sgt_control_core::types::ResolvedTargetInfo;
use sgt_control_core::{diary, trace};

use super::aim::{ResolvedSpot, renamed};
use super::{
    CHANGED_NOTHING, LOOK_AGAIN, MARK_SECONDS, MENU_COMES_WITHIN, Run, Trouble, input, joined, orb,
    stage, window_title,
};
use crate::overlay::computer_control::eyes::{
    Area, FineLook, Patience, Spot, Tick, click_point, front, open_windows, screen_close_up,
    screen_fine_look,
};

impl Run<'_> {
    pub(super) fn click(
        &self,
        step: &Step,
        button: input::Button,
        times: u32,
    ) -> Result<Option<String>, Trouble> {
        let resolved = self.locate_resolved(&step.target)?;
        self.vet_before_click(step, &resolved)?;
        diary::note("  found", || resolved.spot.name.clone());
        let info = self.target_info(&resolved);
        let is_plain = button == input::Button::Left && times == 1;
        let tick = (is_plain && resolved.spot.is_box())
            .then(|| self.eyes.tick(&resolved.spot))
            .flatten();
        let note = self.click_on(&resolved.spot, step, (button, times), tick)?;
        self.record_resolved(info);
        Ok(note)
    }

    pub(super) fn switch(&self, step: &Step, on: bool) -> Result<Option<String>, Trouble> {
        let resolved = self.locate_resolved(&step.target)?;
        self.vet_before_click(step, &resolved)?;
        diary::note("  found", || resolved.spot.name.clone());
        let info = self.target_info(&resolved);
        let tick = self.eyes.tick(&resolved.spot);
        let is_on = tick.as_ref().and_then(Tick::is_on);
        if is_on == Some(on) {
            sgt_control_core::trace_event!("event=switch outcome=already_set");
            self.go_to(&resolved.spot)?;
            self.record_resolved(info);
            return Ok(Some(format!(
                "{:?} was {} already",
                resolved.spot.name,
                state(on)
            )));
        }
        let note = self.click_on(&resolved.spot, step, (input::Button::Left, 1), tick)?;
        self.record_resolved(info);
        if is_on.is_some() {
            return Ok(note);
        }
        let unsure = Some(format!(
            "{:?} was clicked, but it does not tell whether it is {}; see in the picture",
            resolved.spot.name,
            state(on)
        ));
        Ok(joined([note, unsure]))
    }

    /// After target resolution and BEFORE sending mouse input:
    /// Whenever resolution was fuzzy/alternate/grounder/point/closeup/ocr/list,
    /// unnamed, or renamed, ask Decision 2 (`check_resolved_target`) to verify the
    /// exact resolved control (with a tight crop for unnamed/grounder/point/closeup picks).
    /// Rejected targets were already refused centrally by `locate_resolved`.
    pub(super) fn vet_before_click(
        &self,
        step: &Step,
        resolved: &ResolvedSpot,
    ) -> Result<(), Trouble> {
        let info = self.target_info(resolved);
        if !needs_post_resolution_vet(step, &info) {
            return Ok(());
        }
        let crop_jpeg = if matches!(resolved.method, "grounder" | "point" | "closeup" | "ocr")
            || info.name.trim().is_empty()
        {
            screen_close_up(self.screen, click_point(&resolved.spot))
                .ok()
                .map(|(_, jpeg)| jpeg)
        } else {
            None
        };
        let req = ResolvedTargetVetRequest {
            goal: self.goal.clone(),
            context: step.describe(&step.target.label()),
            front_title: window_title(),
            from_url: self.current_url.clone(),
            asked_target: step.target.label(),
            resolved: info,
            rejected_targets: self.rejected_targets.clone(),
            crop_jpeg,
            pre_vet_answered: self.pre_vet_answered,
            changes_state: self.changes_state,
            was_doubted: self.resolved_doubted,
        };
        let verdict =
            check_resolved_target(&self.worker.judge, &req, || Ok(self.reins().check()?))?;
        if !verdict.allowed {
            return Err(Trouble::Problem(
                "wrong_target",
                verdict
                    .reason
                    .unwrap_or_else(|| "resolved target rejected before clicking".to_string()),
            ));
        }
        Ok(())
    }

    fn click_on(
        &self,
        spot: &Spot,
        step: &Step,
        (button, times): (input::Button, u32),
        tick: Option<Tick>,
    ) -> Result<Option<String>, Trouble> {
        self.click_keeps_other_windows(spot)?;
        let was_on = tick.as_ref().and_then(Tick::is_on);
        self.go_to(spot)?;
        let before = screen_fine_look(self.screen)?;
        let menu = self.eyes.open_list();
        let is_in_window = is_in_the_window_itself(spot);
        input::click(button, times, self.reins())?;
        diary::note("  clicked", String::new);
        self.rest(Patience::STEP)?;
        let mut only_closed = menu.is_some_and(|menu| self.only_closed(menu, spot));
        if only_closed && is_in_window && spot.kind == "menu item" {
            // The menu that was meant is still not open.
            input::click(button, times, self.reins())?;
            self.rest(Patience::STEP)?;
            only_closed = self.eyes.open_list().is_none();
        }
        diary::note("  at rest", String::new);
        sgt_control_core::trace_event!(
            "event=click menu_closed_only={only_closed} tick_known={}",
            was_on.is_some()
        );
        let outcome = match (tick, was_on) {
            (Some(tick), Some(was_on)) => ticked(&tick, was_on, spot),
            _ if only_closed => {
                Some("the click closed the open menu; it may have done nothing else".to_string())
            }
            _ => (!self.shows_more_than(&before)?).then(|| format!("the click {CHANGED_NOTHING}")),
        };
        Ok(joined([renamed(&step.target, spot), outcome]))
    }

    pub(super) fn go_to(&self, spot: &Spot) -> Result<(), Trouble> {
        let point = click_point(spot);
        let (mx, my) = self.screen.to_model(point);
        trace::capture_json(
            "pointer_target",
            serde_json::json!({
                "name": spot.name,
                "kind": spot.kind,
                "pixel_xy": [point.0, point.1],
                "model_xy": [mx, my],
                "area": [spot.area.left, spot.area.top, spot.area.width, spot.area.height]
            }),
        );
        stage::mark(spot.area, MARK_SECONDS);
        orb::avoid_point(point.0, point.1);
        let moved = input::glide_to(point, self.reins());
        if moved.is_ok() {
            self.last_pointer.set(Some(point));
        }
        moved
    }

    /// In many programs the first click beside an open menu only closes it.
    fn only_closed(&self, menu: Area, clicked: &Spot) -> bool {
        !menu.contains(clicked.area.center()) && self.eyes.open_list().is_none()
    }

    /// Some menus take most of a second to come up.
    pub(super) fn shows_more_than(&self, before: &FineLook) -> Result<bool, Trouble> {
        let started = Instant::now();
        while !screen_fine_look(self.screen)?.shows_more_than(before) {
            if started.elapsed() >= MENU_COMES_WITHIN {
                return Ok(false);
            }
            self.reins().pause(LOOK_AGAIN)?;
        }
        Ok(true)
    }
}

pub(super) fn needs_post_resolution_vet(step: &Step, info: &ResolvedTargetInfo) -> bool {
    if matches!(
        info.method.as_str(),
        "alternate_name" | "grounder" | "point" | "closeup" | "ocr" | "list"
    ) {
        return true;
    }
    if info.name.trim().is_empty() {
        return true;
    }
    if let Some(asked) = step.target.name.as_deref()
        && plain(asked) != plain(&info.name)
    {
        return true;
    }
    false
}

fn is_in_the_window_itself(spot: &Spot) -> bool {
    let place = click_point(spot);
    let hit = open_windows()
        .into_iter()
        .find(|window| !window.minimized && window.area.contains(place));
    matches!((hit, front()), (Some(hit), Some(front)) if hit.is_same(&front) && !hit.title.is_empty())
}

fn ticked(tick: &Tick, was_on: bool, spot: &Spot) -> Option<String> {
    let name = &spot.name;
    if spot.is_box() && tick.is_on() == Some(was_on) {
        tick.flip();
    }
    let is_on = tick.is_on()?;
    let state = state(is_on);
    Some(match is_on == was_on {
        true => format!("{name:?} cannot be switched and stays {state}"),
        false => format!("{name:?} is {state} now"),
    })
}

fn state(is_on: bool) -> &'static str {
    if is_on { "on" } else { "off" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgt_control_core::steps::{Action, Target};

    #[test]
    fn post_resolution_vet_triggers_for_fuzzy_unnamed_or_renamed_targets() {
        let step = Step {
            action: Action::Click {
                button: input::Button::Left,
                times: 1,
            },
            target: Target {
                id: Some(3),
                name: Some("Open".into()),
                point: None,
            },
            is_optional: false,
        };
        let exact = ResolvedTargetInfo {
            name: "Open".into(),
            kind: "button".into(),
            method: "id".into(),
            ..ResolvedTargetInfo::default()
        };
        assert!(!needs_post_resolution_vet(&step, &exact));
        let owned = ResolvedTargetInfo {
            owner: Some("Row 2".into()),
            ..exact.clone()
        };
        assert!(!needs_post_resolution_vet(&step, &owned));
        let unnamed = ResolvedTargetInfo {
            name: "   ".into(),
            ..exact.clone()
        };
        assert!(needs_post_resolution_vet(&step, &unnamed));
        let grounder = ResolvedTargetInfo {
            method: "grounder".into(),
            ..exact.clone()
        };
        assert!(needs_post_resolution_vet(&step, &grounder));
        let renamed = ResolvedTargetInfo {
            name: "Delete".into(),
            ..exact
        };
        assert!(needs_post_resolution_vet(&step, &renamed));
    }
}
