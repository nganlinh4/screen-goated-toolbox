//! Clicking, and noticing what came of it.

use std::time::Instant;

use super::aim::renamed;
use super::{
    CHANGED_NOTHING, LOOK_AGAIN, MARK_SECONDS, MENU_COMES_WITHIN, Run, Trouble, input, joined, orb,
    stage,
};
use crate::overlay::computer_control::diary;
use crate::overlay::computer_control::eyes::{
    Area, FineLook, Patience, Spot, Tick, front, open_windows,
};
use crate::overlay::computer_control::steps::Step;

impl Run<'_> {
    pub(super) fn click(
        &self,
        step: &Step,
        button: input::Button,
        times: u32,
    ) -> Result<Option<String>, Trouble> {
        let spot = self.locate(&step.target)?;
        diary::note("  found", || spot.name.clone());
        let is_plain = button == input::Button::Left && times == 1;
        let tick = (is_plain && spot.is_box())
            .then(|| self.eyes.tick(&spot))
            .flatten();
        self.click_on(&spot, step, (button, times), tick)
    }

    pub(super) fn switch(&self, step: &Step, on: bool) -> Result<Option<String>, Trouble> {
        let spot = self.locate(&step.target)?;
        diary::note("  found", || spot.name.clone());
        let tick = self.eyes.tick(&spot);
        let is_on = tick.as_ref().and_then(Tick::is_on);
        if is_on == Some(on) {
            crate::overlay::computer_control::trace::event!("event=switch outcome=already_set");
            self.go_to(&spot)?;
            return Ok(Some(format!("{:?} was {} already", spot.name, state(on))));
        }
        let note = self.click_on(&spot, step, (input::Button::Left, 1), tick)?;
        if is_on.is_some() {
            return Ok(note);
        }
        let unsure = Some(format!(
            "{:?} was clicked, but it does not tell whether it is {}; see in the picture",
            spot.name,
            state(on)
        ));
        Ok(joined([note, unsure]))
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
        let before = self.screen.fine_look()?;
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
        crate::overlay::computer_control::trace::event!(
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
        let point = spot.place();
        let (mx, my) = self.screen.to_model(point);
        crate::overlay::computer_control::trace::capture_json(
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
        while !self.screen.fine_look()?.shows_more_than(before) {
            if started.elapsed() >= MENU_COMES_WITHIN {
                return Ok(false);
            }
            self.reins().pause(LOOK_AGAIN)?;
        }
        Ok(true)
    }
}

/// Otherwise it is in something that opened above the window, such as a menu,
/// and that is meant to go once an entry was clicked.
fn is_in_the_window_itself(spot: &Spot) -> bool {
    let place = spot.place();
    let hit = open_windows()
        .into_iter()
        .find(|window| !window.minimized && window.area.contains(place));
    matches!((hit, front()), (Some(hit), Some(front)) if hit.is_same(&front) && !hit.title.is_empty())
}

/// Switch the box without the mouse when the click missed it. A box that is
/// gone, or tells nothing more, closed its window with the click.
fn ticked(tick: &Tick, was_on: bool, spot: &Spot) -> Option<String> {
    let name = &spot.name;
    // Buttons may take a moment longer to tell, and would be pressed twice.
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
