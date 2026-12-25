//! Controls that look alike, told apart: one of them found again after its list
//! moved, and all of them, to go through one after another.

use std::collections::HashSet;

use super::matching::{has_words, plain};
use super::names::{Control, Reader, is_kind};
use super::page::{ControlSummary, can_own, is_same_name, owns, short_to};
use super::{Eyes, Screen, Spot, find::spot, written};

/// The name of an entry can be all of its text.
const MOST_OWNER_CHARS: usize = 60;

#[derive(Debug, PartialEq)]
pub(in crate::overlay::computer_control) enum Again {
    Here(Spot),
    /// Others of that name may be there, but not this one.
    Gone,
    /// No other has its name, or its program does not tell them apart.
    Unknown,
}

/// Which controls are meant.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::overlay::computer_control) struct Which {
    /// Nothing when each has a name of its own.
    pub name: Option<String>,
    pub kind: Option<String>,
    /// Words in the name of the entries they belong to.
    pub within: Option<String>,
}

impl Which {
    fn of_kind(kind: &str) -> Self {
        Self {
            kind: Some(kind.to_string()),
            ..Self::default()
        }
    }
}

/// One of them, as it is now.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct One {
    pub spot: Spot,
    pub owner: Option<String>,
    mark: u64,
}

impl One {
    /// Whether both are one and the same control, wherever it is by now.
    pub(in crate::overlay::computer_control) fn is(&self, other: &Self) -> bool {
        let is_there = match (self.mark, other.mark) {
            (0, 0) => self.spot.area == other.spot.area,
            (one, other) => one == other,
        };
        is_there && self.spot.name == other.spot.name && self.is_owned_like(other)
    }

    /// Entries change a little when something is done to them, such as a count.
    /// Lists that reuse their rows change them altogether.
    fn is_owned_like(&self, other: &Self) -> bool {
        let words = |one: &Self| plain(one.owner.as_deref().unwrap_or_default());
        let (one, other) = (words(self), words(other));
        let (one, other): (Vec<&str>, Vec<&str>) =
            (one.split(' ').collect(), other.split(' ').collect());
        let shared = one.iter().filter(|word| other.contains(word)).count();
        shared * 2 >= one.len().max(other.len())
    }

    pub(in crate::overlay::computer_control) fn is_called_like(&self, other: &Self) -> bool {
        self.spot.name == other.spot.name && self.owner == other.owner
    }

    /// Its name, and whose it is.
    pub(in crate::overlay::computer_control) fn label(&self) -> String {
        match &self.owner {
            Some(owner) => format!(
                "{} in {}",
                self.spot.name,
                short_to(owner, MOST_OWNER_CHARS)
            ),
            None => self.spot.name.clone(),
        }
    }

    #[cfg(test)]
    pub(in crate::overlay::computer_control) fn sample(
        name: &str,
        owner: Option<&str>,
        mark: u64,
    ) -> Self {
        let control = Control {
            name: name.to_string(),
            ..Control::default()
        };
        Self {
            spot: spot(&control),
            owner: owner.map(str::to_string),
            mark,
        }
    }
}

impl Eyes {
    /// The control that was shown as `known`, even when it moved since. Only
    /// one of several with the same name needs this.
    pub(in crate::overlay::computer_control) fn again(
        &self,
        screen: Screen,
        known: &ControlSummary,
    ) -> Again {
        if known.mark == 0 || !known.has_namesake {
            return Again::Unknown;
        }
        match marked(&self.controls(screen), known) {
            Again::Gone if !self.keeps_marks(screen, &Which::of_kind(known.kind)) => Again::Unknown,
            found => found,
        }
    }

    /// Whether a program gives a control the same mark each time it is asked.
    pub(in crate::overlay::computer_control) fn keeps_marks(
        &self,
        screen: Screen,
        which: &Which,
    ) -> bool {
        let marks = || -> HashSet<u64> {
            let found = self.every(screen, which);
            found.into_iter().map(|one| one.mark).collect()
        };
        let (before, now) = (marks(), marks());
        before.intersection(&now).any(|mark| *mark != 0)
    }

    /// All that are in view, from the top down.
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

    /// Where it is now. Its name may say by now what was done to it.
    pub(in crate::overlay::computer_control) fn still(
        &self,
        screen: Screen,
        one: &One,
    ) -> Option<Spot> {
        let layers = self.reader.around(one.spot.place());
        if one.mark != 0 && layers.iter().any(|layer| layer.mark == one.mark) {
            return Some(one.spot.clone());
        }
        let is_it = |now: &One| match one.mark {
            0 => now.is(one),
            mark => now.mark == mark && now.is_owned_like(one),
        };
        let now = self.every(screen, &Which::of_kind(one.spot.kind));
        now.into_iter().find(is_it).map(|now| now.spot)
    }

    /// Whether a click at its place reaches it. A bar that stays at the top of
    /// a page can lie above it.
    pub(in crate::overlay::computer_control) fn is_exposed(&self, one: &One) -> bool {
        let layers = self.reader.around(one.spot.place());
        one.mark == 0
            || layers.iter().any(|layer| layer.mark == one.mark)
            || layers
                .first()
                .is_some_and(|hit| one.spot.area.clipped_to(hit.area) == one.spot.area)
    }
}

fn marked(controls: &[Control], known: &ControlSummary) -> Again {
    controls
        .iter()
        .find(|control| {
            control.mark == known.mark
                && control.kind == known.kind
                && is_same_name(&known.name, &control.name)
        })
        .map_or(Again::Gone, |control| Again::Here(spot(control)))
}

fn fitting(controls: &[Control], which: &Which) -> Vec<One> {
    let wanted = |field: &Option<String>| field.as_deref().map(plain).filter(|it| !it.is_empty());
    let (name, kind, within) = (
        wanted(&which.name),
        wanted(&which.kind).filter(|kind| is_kind(kind) || kind == written::KIND),
        wanted(&which.within),
    );
    if name.is_none() && kind.is_none() {
        return Vec::new();
    }
    let mut found: Vec<&Control> = controls
        .iter()
        .filter(|control| control.enabled && !matches!(control.kind, "" | "page" | "text"))
        .filter(|control| kind.as_deref().is_none_or(|kind| kind == control.kind))
        .collect();
    if let Some(name) = &name {
        let is_exact = |control: &&Control| plain(&control.name) == *name;
        match found.iter().any(is_exact) {
            true => found.retain(is_exact),
            false => found.retain(|control| has_words(&plain(&control.name), name)),
        }
    }
    if let Some(within) = &within {
        found.retain(|control| {
            let owners = controls
                .iter()
                .filter(|it| can_own(it) && owns(it, control));
            std::iter::once(*control)
                .chain(owners)
                .any(|it| has_words(&plain(&it.name), within))
        });
    }
    found.sort_by_key(|control| (control.area.top, control.area.left));
    found.dedup_by(|one, other| one.area == other.area && one.name == other.name);
    let size = |control: &Control| i64::from(control.area.width) * i64::from(control.area.height);
    let one = |control: &Control| One {
        spot: spot(control),
        owner: controls
            .iter()
            .filter(|it| can_own(it) && owns(it, control))
            .min_by_key(|it| size(it))
            .map(|owner| owner.name.clone()),
        mark: control.mark,
    };
    found.into_iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::eyes::Area;

    fn control(name: &str, kind: &'static str, mark: u64, area: [i32; 4]) -> Control {
        let [left, top, width, height] = area;
        Control {
            name: name.to_string(),
            kind,
            area: Area {
                left,
                top,
                width,
                height,
            },
            enabled: true,
            mark,
            ..Control::default()
        }
    }

    fn entries(names: &[&str]) -> Vec<Control> {
        let mut controls = Vec::new();
        for (at, name) in names.iter().enumerate() {
            let top = at as i32 * 50;
            controls.push(control(name, "", 100 + at as u64, [0, top, 500, 50]));
            controls.push(control("Keep", "button", at as u64 + 1, [10, top, 20, 20]));
            controls.push(control("Drop", "button", at as u64 + 11, [40, top, 20, 20]));
        }
        controls
    }

    fn which(name: &str, kind: &str, within: &str) -> Which {
        let given = |text: &str| (!text.is_empty()).then(|| text.to_string());
        Which {
            name: given(name),
            kind: given(kind),
            within: given(within),
        }
    }

    #[test]
    fn only_the_same_button_of_the_entries_that_are_meant() {
        let controls = entries(&["North, first", "South, second", "North, third"]);
        let labels = |which: &Which| -> Vec<String> {
            fitting(&controls, which).iter().map(One::label).collect()
        };
        assert_eq!(
            labels(&which("drop", "button", "north")),
            ["Drop in North, first", "Drop in North, third"]
        );
        assert_eq!(labels(&which("Keep", "", "")).len(), 3);
        assert!(labels(&which("Keep", "link", "")).is_empty());
        assert!(labels(&which("Kee", "", "")).is_empty());
        // The model may call a kind something that no program does.
        assert_eq!(labels(&which("Keep", "icon", "")).len(), 3);
        assert!(labels(&which("", "icon", "")).is_empty());
    }

    #[test]
    fn a_part_of_the_name_counts_only_when_no_name_is_equal() {
        let controls = [
            control("Lamp, small", "link", 1, [0, 0, 90, 20]),
            control("Desk lamp", "link", 2, [0, 30, 90, 20]),
            control("Contact", "link", 3, [0, 60, 90, 20]),
        ];
        let names = |name: &str| -> Vec<String> {
            let found = fitting(&controls, &which(name, "link", ""));
            found.into_iter().map(|one| one.spot.name).collect()
        };
        assert_eq!(names("lamp"), ["Lamp, small", "Desk lamp"]);
        assert_eq!(names("desk lamp"), ["Desk lamp"]);
        assert_eq!(names("").len(), 3);
    }

    #[test]
    fn a_button_that_moved_up_is_not_the_one_that_was_there() {
        let shown = entries(&["First", "Second"]);
        let known = |mark: u64| ControlSummary {
            id: 1,
            name: "Drop".to_string(),
            kind: "button",
            state: "",
            focused: false,
            actionable: true,
            area: shown[2].area,
            x: 0,
            y: 0,
            mark,
            has_namesake: true,
            owner: None,
        };
        // The first entry is gone, and the second one took its place.
        let mut now = entries(&["Second"]);
        now[2].mark = 12;
        assert_eq!(marked(&now, &known(11)), Again::Gone);
        assert_eq!(marked(&now, &known(12)), Again::Here(spot(&now[2])));
    }

    #[test]
    fn a_reused_row_holds_another_thing() {
        let liked = One::sample("Like", Some("Entry by Ada, 5 likes"), 7);
        assert!(liked.is(&One::sample("Like", Some("Entry by Ada, 6 likes"), 7)));
        assert!(!liked.is(&One::sample("Like", Some("Notes of the harbour"), 7)));
        assert!(!liked.is(&One::sample("Like", Some("Entry by Ada, 5 likes"), 8)));
    }
}
