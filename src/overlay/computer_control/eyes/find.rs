//! Looking for one thing: by its name, by words that are only drawn, and by
//! the list the model was shown.

use std::collections::HashSet;

use sgt_control_core::eyes_shared::{
    Again, Finding, One, Spot, Which, fitting, marked, matching, matching::Match, plain,
};
use sgt_control_core::types::{Area, Control, ControlSummary, Screen};

use super::names::Reader;
use super::page::listed;
use super::{Eyes, capture, on_screen, scale_at, tick, windows, written, written_in};

/// So many options can be judged at once.
const MOST_CHOICES: usize = 200;
/// How far off the model's places are at most, in thousandths of the screen.
const NEAR: f64 = 220.0;

pub(in crate::overlay::computer_control) fn click_point(spot: &Spot) -> (i32, i32) {
    if spot.is_box() {
        tick::place_of_box(spot.area, scale_at((spot.area.left, spot.area.top)))
    } else {
        spot.area.center()
    }
}

impl Eyes {
    /// Find the control called `name`; `hint` is where the model saw it.
    pub(in crate::overlay::computer_control) fn find(
        &self,
        screen: Screen,
        name: &str,
        hint: Option<(i32, i32)>,
    ) -> Finding {
        let hint_in_model = hint.map(|point| {
            let (x, y) = screen.to_model(point);
            (f64::from(x), f64::from(y))
        });
        let place = |control: &Control| {
            let (x, y) = screen.to_model(control.area.center());
            (f64::from(x), f64::from(y))
        };
        // Drawn words may be any text, so with a rough place only those around
        // it count.
        let is_within_reach = |control: &Control| {
            control.kind != written::KIND
                || hint.is_none_or(|point| is_near(screen, control.area.center(), point))
        };
        let front = windows::front_group();
        let mut listed = self.controls(screen);
        listed.retain(is_within_reach);
        if let Some(finding) = settle_match(&listed, name, hint_in_model, place, screen) {
            return finding;
        }
        // Not a control of the app in front: any visible text there, then the
        // windows behind it, which include the taskbar.
        let mut wider: Vec<Control> = front
            .iter()
            .flat_map(|window| {
                self.reader
                    .containing(window.handle(), name)
                    .unwrap_or_default()
            })
            .filter_map(|control| on_screen(control, screen))
            .collect();
        if let Some(finding) = settle_match(&wider, name, hint_in_model, place, screen) {
            return finding;
        }
        // Words drawn on a canvas, game, or image (native Windows OCR on live
        // rendered screen pixels).
        wider = written::labels_in(screen.area)
            .unwrap_or_else(|_| front.iter().flat_map(written_in).collect())
            .into_iter()
            .filter_map(|control| on_screen(control, screen))
            .filter(is_within_reach)
            .collect();
        if let Some(finding) = settle_match(&wider, name, hint_in_model, place, screen) {
            return finding;
        }
        let open: Vec<_> = windows::open()
            .into_iter()
            .filter(|window| !window.minimized)
            .collect();
        wider = open
            .iter()
            .enumerate()
            .filter(|(_, window)| hint.is_none_or(|point| window.area.contains(point)))
            .take(6)
            .flat_map(|(depth, window)| {
                let is_covered = |control: &Control| {
                    let center = control.area.center();
                    open[..depth].iter().any(|over| over.area.contains(center))
                };
                let mut controls = self.reader.controls(window.handle()).unwrap_or_default();
                controls.retain(|control| !is_covered(control));
                controls
            })
            .filter_map(|control| on_screen(control, screen))
            .collect();
        settle_match(&wider, name, hint_in_model, place, screen).unwrap_or(Finding::Missing)
    }

    /// The controls in front that can be used now, each name once.
    pub(in crate::overlay::computer_control) fn choices(&self, screen: Screen) -> Vec<Spot> {
        let mut known = std::collections::HashSet::new();
        self.controls(screen)
            .iter()
            .filter(|control| control.enabled && !control.kind.is_empty())
            .filter(|control| !control.name.trim().is_empty() && known.insert(&control.name))
            .take(MOST_CHOICES)
            .map(spot)
            .collect()
    }

    /// A control the model was shown, as it is now. `None` when anything else
    /// lies at its place: the list may be older than the screen.
    pub(in crate::overlay::computer_control) fn listed_now(
        &self,
        screen: Screen,
        known: &ControlSummary,
    ) -> Option<Spot> {
        let there = match known.kind.as_str() {
            written::KIND => windows::front_group().iter().flat_map(written_in).collect(),
            _ => self.reader.around(known.area.center()),
        };
        there
            .into_iter()
            .filter_map(|control| on_screen(control, screen))
            .find(|control| is_still(known, control))
            .map(|control| Spot::from_control(&control))
    }

    /// Re-find a moved control only by its recorded accessibility identity.
    pub(in crate::overlay::computer_control) fn again(
        &self,
        screen: Screen,
        known: &ControlSummary,
    ) -> Again {
        if known.mark.is_none() {
            return Again::Unknown;
        }
        match marked(&self.controls(screen), known) {
            Again::Gone if !self.keeps_marks(screen, &Which::of_kind(&known.kind)) => {
                Again::Unknown
            }
            found => found,
        }
    }

    /// Whether a program keeps the same runtime mark across successive reads.
    pub(in crate::overlay::computer_control) fn keeps_marks(
        &self,
        screen: Screen,
        which: &Which,
    ) -> bool {
        let marks = || -> HashSet<String> {
            self.every(screen, which)
                .into_iter()
                .filter_map(|one| one.mark)
                .collect()
        };
        let (before, now) = (marks(), marks());
        before.intersection(&now).next().is_some()
    }

    /// All visible controls matching `which`, in reading order.
    pub(in crate::overlay::computer_control) fn every(
        &self,
        screen: Screen,
        which: &Which,
    ) -> Vec<One> {
        fitting(
            &self.controls_read_by(screen, Reader::grouped_controls),
            which,
        )
    }

    /// Where `one` is now (following its mark across moves or updates).
    pub(in crate::overlay::computer_control) fn still(
        &self,
        screen: Screen,
        one: &One,
    ) -> Option<Spot> {
        let layers = self.reader.around(click_point(&one.spot));
        if let Some(mark) = one.mark.as_deref()
            && layers
                .iter()
                .any(|layer| layer.mark.as_deref() == Some(mark))
        {
            return Some(one.spot.clone());
        }
        let is_it = |now: &One| match one.mark.as_deref() {
            None => now.is(one),
            Some(mark) => now.mark.as_deref() == Some(mark) && now.is_owned_like(one),
        };
        self.every(screen, &Which::of_kind(&one.spot.kind))
            .into_iter()
            .find(is_it)
            .map(|now| now.spot)
    }

    /// Whether a click at `one`'s center reaches it without a sticky bar covering it.
    pub(in crate::overlay::computer_control) fn is_exposed(&self, one: &One) -> bool {
        let layers = self.reader.around(click_point(&one.spot));
        one.mark.is_none()
            || layers
                .iter()
                .any(|layer| layer.mark.as_deref() == one.mark.as_deref())
            || layers
                .first()
                .is_some_and(|hit| one.spot.area.clipped_to(hit.area) == one.spot.area)
    }

    /// Everything that can be read in the window in front.
    pub(in crate::overlay::computer_control) fn written(&self) -> Vec<Spot> {
        let labels = windows::front().map(|window| written_in(&window));
        labels.unwrap_or_default().iter().map(spot).collect()
    }

    /// OCR labels read directly from live rendered pixels inside `area`. What
    /// lies under our own drawings comes from the window itself.
    pub(in crate::overlay::computer_control) fn written_in_area(&self, area: Area) -> Vec<Spot> {
        let mut labels = written::labels_in(area).unwrap_or_default();
        let ours = written::Ours::now();
        if ours.touch(area) {
            let under = windows::front().map(|window| written_in(&window));
            labels.extend(under.unwrap_or_default().into_iter().filter(|label| {
                let center = label.area.center();
                area.contains(center) && ours.cover(center)
            }));
        }
        labels.iter().map(spot).collect()
    }

    /// The words `name`, drawn once in the window in front or nearest to `hint`.
    pub(in crate::overlay::computer_control) fn reads_exactly(
        &self,
        name: &str,
        hint: Option<(i32, i32)>,
    ) -> Option<Spot> {
        let name = plain(name);
        let screen = capture::in_use().ok()?;
        let mut found = self.written();
        found.retain(|label| {
            plain(&label.name) == name
                && hint.is_none_or(|hint| is_near(screen, label.area.center(), hint))
        });
        match hint {
            Some((x, y)) => found.into_iter().min_by_key(|label| {
                let center = label.area.center();
                (center.0 - x).abs() + (center.1 - y).abs()
            }),
            None => found.pop().filter(|_| found.is_empty()),
        }
    }

    /// What can be read there, for places that have no name.
    pub(in crate::overlay::computer_control) fn written_at(
        &self,
        point: (i32, i32),
    ) -> Option<String> {
        let mut labels = self.written().into_iter();
        labels
            .find(|label| label.area.with_margin().contains(point))
            .map(|label| label.name)
    }
}

fn is_near(screen: Screen, one: (i32, i32), other: (i32, i32)) -> bool {
    let ((ax, ay), (bx, by)) = (screen.to_model(one), screen.to_model(other));
    f64::from(ax - bx).hypot(f64::from(ay - by)) <= NEAR
}

pub(super) fn spot(control: &Control) -> Spot {
    Spot::from_control(control)
}

fn settle_match(
    controls: &[Control],
    name: &str,
    hint: Option<(f64, f64)>,
    place: impl Fn(&Control) -> (f64, f64),
    screen: Screen,
) -> Option<Finding> {
    match matching::pick(controls, name, hint, place) {
        Match::One(index) => {
            let control = &controls[index];
            Some(Finding::Found(spot(control)))
        }
        Match::Several(indexes) => {
            let places = indexes
                .iter()
                .take(12)
                .map(|&index| listed(&controls[index], screen))
                .collect::<Vec<_>>();
            Some(Finding::Several(
                spot(&controls[indexes[0]]),
                places.join("; "),
            ))
        }
        Match::None => None,
    }
}

/// Whether what is there now is the control that was listed.
fn is_still(known: &ControlSummary, now: &Control) -> bool {
    let is_another = known.mark.is_some() && known.mark != now.mark;
    !is_another
        && !now.is_offscreen
        && now.enabled
        && (known.href.is_none() || known.href == now.href)
        && (now.owner.is_none() || known.owner.is_none() || known.owner == now.owner)
        && now.kind == known.kind
        && super::is_same_name(&known.name, &now.name)
        && now.area.contains(known.area.center())
        && known.area.contains(now.area.center())
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::super::Area;

    const SCREEN: Screen = Screen {
        area: Area {
            left: 0,
            top: 0,
            width: 1000,
            height: 1000,
        },
        number: 1,
        count: 1,
    };

    fn control(name: &str, kind: &str, rank: usize, x: i32) -> Control {
        Control {
            name: name.to_string(),
            kind: kind.to_string(),
            rank,
            area: Area {
                left: x,
                top: 20,
                width: 20,
                height: 20,
            },
            enabled: true,
            ..Control::default()
        }
    }

    #[test]
    fn several_equal_names_come_back_with_their_places() {
        let controls = [
            control("Delete", "button", 2, 100),
            control("Delete", "button", 2, 500),
        ];
        let place = |c: &Control| {
            let (x, y) = c.area.center();
            (f64::from(x), f64::from(y))
        };
        assert_eq!(
            settle_match(&controls, "Delete", None, place, SCREEN),
            Some(Finding::Several(
                spot(&controls[0]),
                "\"Delete\" 110,30; \"Delete\" 510,30".to_string()
            ))
        );
        assert_eq!(settle_match(&controls, "Send", None, place, SCREEN), None);
    }

    #[test]
    fn a_listed_control_is_only_used_while_it_is_still_there() {
        let known = ControlSummary {
            id: 5,
            name: "Entry 12".to_string(),
            kind: "row".to_string(),
            state: String::new(),
            focused: false,
            actionable: true,
            area: control("", "", 0, 100).area,
            x: 110,
            y: 30,
            mark: Some("3".to_string()),
            has_namesake: false,
            owner: None,
            ..ControlSummary::default()
        };
        let marked = |mark: &str| Control {
            mark: Some(mark.to_string()),
            ..control("Entry 12", "row", 1, 100)
        };
        assert!(is_still(&known, &marked("3")) && !is_still(&known, &marked("4")));
        assert!(!is_still(&known, &control("Entry 12", "row", 1, 100)));
        let mut hidden = marked("3");
        hidden.is_offscreen = true;
        assert!(!is_still(&known, &hidden));
        let known = ControlSummary {
            mark: None,
            ..known
        };
        assert!(is_still(&known, &control("Entry 12", "row", 1, 100)));
        // It grew, and is still around the same place.
        assert!(is_still(&known, &control("Entry 12", "row", 1, 104)));
        // The list moved on, something else came up, or it is elsewhere now.
        assert!(!is_still(&known, &control("Entry 13", "row", 1, 100)));
        assert!(!is_still(&known, &control("Entry 12", "button", 1, 100)));
        assert!(!is_still(&known, &control("Entry 12", "row", 1, 300)));
    }

    #[test]
    fn words_far_from_the_place_are_other_words() {
        assert!(is_near(SCREEN, (500, 500), (600, 620)));
        assert!(!is_near(SCREEN, (500, 500), (900, 500)));
    }
}
