//! Things without a name, found by how they look. The local model says where,
//! but names a place for everything; accessibility, the words around it or the
//! judge say whether that is it.

use sgt_control_core::closeup::{self, Closeup};
use sgt_control_core::diary;
use sgt_control_core::hands_shared::SEEN;
use sgt_control_core::steps::Target;

use super::super::{Run, Trouble, window_title};
use super::ResolvedSpot;
use crate::overlay::computer_control::eyes::{
    Area, Control, Spot, front, likeness, plain, window_at,
};
use crate::overlay::computer_control::grounder::Search;
use crate::overlay::computer_control::hands::browser::is_browser;
use crate::overlay::computer_control::host::eyes::WindowsHostEyes;
use crate::overlay::computer_control::orb;

/// What can be learned about a place without touching it.
enum There {
    Called(Control),
    /// Part of a page, which has no hints for its unnamed things.
    Page,
    Unknown,
}

impl Run<'_> {
    /// An entry of a list that only draws its words, too small to be read.
    pub(super) fn in_open_list(
        &self,
        target: &Target,
        search: &Search,
    ) -> Result<Option<Spot>, Trouble> {
        let (Some(name), Some(list)) = (&target.name, self.eyes.open_list()) else {
            return Ok(None);
        };
        if let Some((x, y)) = target.point
            && !list.with_margin().contains(self.screen.to_pixels(x, y))
        {
            return Ok(None);
        }
        let place = search
            .anywhere(|| self.go_on())?
            .filter(|&place| list.contains(place));
        let seen = self.close_look(name, place.unwrap_or_else(|| list.center()))?;
        let point = match (seen, place) {
            (Some(seen), Some(place)) => seen.confirm(place),
            (Some(Closeup::At(point)), None) => Some(point),
            _ => None,
        };
        let Some(point) = point.filter(|&point| list.contains(point)) else {
            return Ok(None);
        };
        diary::note("  in list", || format!("{name:?} {point:?}"));
        Ok(Some(Spot {
            area: Area::around(point),
            name: name.clone(),
            kind: "menu item".to_string(),
            is_written: false,
            password: false,
            ..Spot::default()
        }))
    }

    /// Something the model gave no place for. Only the local model says that it
    /// is on the screen at all, so the judge has to see it there too.
    pub(super) fn by_look(
        &self,
        target: &Target,
        search: &Search,
    ) -> Result<Option<Spot>, Trouble> {
        let Some(name) = &target.name else {
            return Ok(None);
        };
        let Some(place) = search.anywhere(|| self.go_on())? else {
            return Ok(None);
        };
        let seen = self.close_look(name, place)?;
        let Some(point) = seen.and_then(|seen| seen.confirm(place)) else {
            return Ok(None);
        };
        if let There::Called(there) = self.there(point)
            && !self.is_meant(name, &there)?
        {
            return Ok(None);
        }
        sgt_control_core::trace_event!("event=target method=local_grounder");
        Ok(Some(self.seen_only(target, point, SEEN)))
    }

    /// At or near the place the model gave.
    pub(super) fn by_place(
        &self,
        target: &Target,
        search: Option<&Search>,
        place: (i32, i32),
    ) -> Result<ResolvedSpot, Trouble> {
        let model_pt = target.point.map(|(x, y)| (x as f32, y as f32));
        // The local model knows only how things look. It moved a place in the
        // middle of the right text onto a picture beside it.
        if let (Some(name), There::Called(there)) = (&target.name, self.there(place))
            && self.is_meant(name, &there)?
        {
            let spot = self.seen_only(target, place, SEEN);
            if !self.is_spot_rejected(&spot, model_pt) {
                sgt_control_core::trace_event!("event=target method=given_place");
                return Ok(ResolvedSpot::new(spot, "point", model_pt));
            }
        }
        if let Some(search) = search
            && let Some(point) = search.near(place, || self.go_on())?
            && is_in_same_program(place, point)
        {
            let spot = self.seen_only(target, point, SEEN);
            if !self.is_spot_rejected(&spot, model_pt) {
                match self.make_sure_of(target, point) {
                    Ok(()) => {
                        sgt_control_core::trace_event!("event=target method=local_grounder");
                        return Ok(ResolvedSpot::new(spot, "grounder", model_pt));
                    }
                    // It found something else. The given place may still be right.
                    Err(Trouble::Problem(..)) => {}
                    Err(stopped) => return Err(stopped),
                }
            }
        }
        let seen = self.look_closely(target, place)?;
        let point = seen.unwrap_or(place);
        self.make_sure_of(target, point)?;
        let method = if seen.is_some() { "closeup" } else { "point" };
        sgt_control_core::trace_event!("event=target method={method}");
        Ok(ResolvedSpot::new(
            self.seen_only(target, point, if seen.is_some() { SEEN } else { "" }),
            method,
            model_pt,
        ))
    }

    /// Where near a rough place the judge sees the target, when nothing at the
    /// place itself says what it is.
    fn look_closely(
        &self,
        target: &Target,
        place: (i32, i32),
    ) -> Result<Option<(i32, i32)>, Trouble> {
        let has_content = self
            .eyes
            .at(place)
            .is_some_and(|it| !it.name.trim().is_empty())
            || self.eyes.written_at(place).is_some();
        let (_, model_y) = self.screen.to_model(place);
        let in_browser_content = model_y > 180 && is_in_browser(place);
        let name = match &target.name {
            Some(name) if !has_content && !in_browser_content && name.chars().count() <= 24 => name,
            _ => return Ok(None),
        };
        let Some(Closeup::At(point)) = self.close_look(name, place)? else {
            return Ok(None);
        };
        diary::note("  closely", || format!("{name:?} {place:?} -> {point:?}"));
        Ok(Some(point))
    }

    /// Let the judge look at the screen around `place`. `None` when it could
    /// not be asked.
    fn close_look(&self, name: &str, place: (i32, i32)) -> Result<Option<Closeup>, Trouble> {
        let judge = &self.worker.judge;
        let host_eyes = WindowsHostEyes;
        let check = || self.go_on();
        match closeup::find(
            judge,
            &host_eyes,
            name,
            &window_title(),
            self.screen,
            place,
            check,
        ) {
            // Our own words name the thing, but are not the thing.
            Ok(Closeup::At(point)) if orb::covered().iter().any(|own| own.contains(point)) => {
                Ok(Some(Closeup::NotThere))
            }
            Ok(seen) => Ok(Some(seen)),
            Err(Trouble::Problem(_, problem)) => {
                crate::log_info!("[Control] no close look: {problem}");
                Ok(None)
            }
            Err(stopped) => Err(stopped),
        }
    }

    /// Places are rough. When something with a name lies there that has nothing
    /// in common with the name that was given, it may be the neighbour.
    fn make_sure_of(&self, target: &Target, point: (i32, i32)) -> Result<(), Trouble> {
        let Some(name) = &target.name else {
            return Ok(());
        };
        let there = match self.there(point) {
            There::Called(there) => there,
            There::Page => return Ok(()),
            There::Unknown => match self.tooltip_at(&self.seen_only(target, point, ""))? {
                Some(hint) => Control {
                    name: hint,
                    kind: "button".to_string(),
                    ..Control::default()
                },
                None => return Ok(()),
            },
        };
        if self.is_meant(name, &there)? {
            return Ok(());
        }
        Err(Trouble::Problem(
            "wrong_target",
            format!(
                "nothing is called {name:?}, and at that place is the {} {:?}. Look again for the \
                 right name or place",
                there.kind, there.name
            ),
        ))
    }

    fn there(&self, point: (i32, i32)) -> There {
        let under = self.eyes.at(point);
        if let Some(control) = under.as_ref().filter(|control| tells_something(control)) {
            return match control.kind.as_str() {
                "page" => There::Page,
                _ => There::Called(control.clone()),
            };
        }
        if let Some(written) = self.eyes.written_at(point) {
            return There::Called(Control {
                name: written,
                kind: "text".to_string(),
                ..Control::default()
            });
        }
        let is_page = under
            .is_some_and(|control| control.kind == "page" || !control.name.trim().is_empty())
            || is_in_browser(point);
        if is_page { There::Page } else { There::Unknown }
    }

    fn is_meant(&self, name: &str, there: &Control) -> Result<bool, Trouble> {
        Ok(likeness(&plain(name), &plain(&there.name)) > 0.0
            || self.could_be_target(name, there)?)
    }

    /// A target visible only in the image. `kind` is [`SEEN`] when more than the
    /// given place says that it is there.
    fn seen_only(&self, target: &Target, point: (i32, i32), kind: &'static str) -> Spot {
        let under = self.eyes.at(point);
        let label = target
            .name
            .clone()
            .or_else(|| self.eyes.written_at(point))
            .unwrap_or_default();
        Spot {
            area: Area::around(point),
            name: match under.as_ref().filter(|control| tells_something(control)) {
                Some(control) if label.is_empty() => control.name.clone(),
                Some(control) => format!("{label} ({})", control.name),
                None => label,
            },
            kind: kind.to_string(),
            is_written: false,
            password: under.as_ref().is_some_and(|control| control.password),
            mark: under.as_ref().and_then(|control| control.mark.clone()),
            href: under.as_ref().and_then(|control| control.href.clone()),
            owner: under.and_then(|control| control.owner),
        }
    }

    fn go_on(&self) -> Result<(), Trouble> {
        Ok(self.reins().check()?)
    }
}

/// What lies beside the window in front, such as the taskbar, is no page.
fn is_in_browser(point: (i32, i32)) -> bool {
    front().is_some_and(|window| window.area.contains(point) && is_browser(&window))
}

/// A rough place may be off by some buttons, but not by a whole program.
fn is_in_same_program(place: (i32, i32), point: (i32, i32)) -> bool {
    match (window_at(place), window_at(point)) {
        (Some(meant), Some(found)) => meant.is_of_same_program(&found),
        (meant, found) => meant.is_none() && found.is_none(),
    }
}

/// Programs that draw everything themselves have one name for the whole window.
fn tells_something(control: &Control) -> bool {
    let size = |area: Area| i64::from(area.width) * i64::from(area.height);
    let window = front().map_or(0, |window| size(window.area));
    !control.name.trim().is_empty() && size(control.area) * 2 < window
}
