//! Controls that look alike, told apart: one of them found again after its list
//! moved, and all of them, to go through one after another.

use super::matching::{has_words, plain};
use super::page_listing::{is_same_name, short_to};
use super::page_selection::{WRITTEN_KIND, can_own, is_known_kind, owns};
use crate::types::{Area, Control, ControlSummary};

/// The name of an entry can be all of its text.
const MOST_OWNER_CHARS: usize = 60;

/// Location and identity metadata for one resolved UI target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    pub area: Area,
    pub name: String,
    pub kind: String,
    /// Read from pixels via OCR rather than backed by an accessibility node.
    pub is_written: bool,
    pub password: bool,
    pub owner: Option<String>,
    pub mark: Option<String>,
    pub href: Option<String>,
}

impl Spot {
    pub fn from_control(control: &Control) -> Self {
        Self {
            area: control.area,
            name: control.name.clone(),
            kind: control.kind.clone(),
            is_written: control.kind == WRITTEN_KIND,
            password: control.password,
            owner: control.owner.clone(),
            mark: control.mark.clone(),
            href: control.href.clone(),
        }
    }

    pub fn is_box(&self) -> bool {
        self.kind == "checkbox"
    }

    pub fn place(&self) -> (i32, i32) {
        self.area.center()
    }
}

/// Outcome of locating a single target name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    Found(Spot),
    Several(Spot, String),
    Missing,
}

/// Observed position of a tracked overlay tie relative to where it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Seen(i32, i32),
    Hidden,
    Gone,
}

/// Result of re-finding one of several identically named controls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Again {
    Here(Spot),
    /// Others of that name may be there, but not this one.
    Gone,
    /// No other has its name, or its program does not tell them apart.
    Unknown,
}

/// Which controls are meant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Which {
    /// Nothing when each has a name of its own.
    pub name: Option<String>,
    pub kind: Option<String>,
    /// Words in the name of the entries they belong to.
    pub within: Option<String>,
}

impl Which {
    pub fn of_kind(kind: &str) -> Self {
        Self {
            kind: Some(kind.to_string()),
            ..Self::default()
        }
    }
}

/// One of them, as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct One {
    pub spot: Spot,
    pub owner: Option<String>,
    pub mark: Option<String>,
}

impl One {
    /// Whether both are one and the same control, wherever it is by now.
    pub fn is(&self, other: &Self) -> bool {
        let is_there = match (&self.mark, &other.mark) {
            (None, None) => self.spot.area == other.spot.area,
            (Some(one), Some(other)) => one == other,
            _ => false,
        };
        is_there && self.spot.name == other.spot.name && self.is_owned_like(other)
    }

    /// Entries change a little when something is done to them, such as a count.
    /// Lists that reuse their rows change them altogether.
    pub fn is_owned_like(&self, other: &Self) -> bool {
        let words = |one: &Self| plain(one.owner.as_deref().unwrap_or_default());
        let (one, other) = (words(self), words(other));
        let (one, other): (Vec<&str>, Vec<&str>) =
            (one.split(' ').collect(), other.split(' ').collect());
        let shared = one.iter().filter(|word| other.contains(word)).count();
        shared * 2 >= one.len().max(other.len())
    }

    pub fn is_called_like(&self, other: &Self) -> bool {
        self.spot.name == other.spot.name && self.owner == other.owner
    }

    /// Its name, and whose it is.
    pub fn label(&self) -> String {
        match &self.owner {
            Some(owner) => format!(
                "{} in {}",
                self.spot.name,
                short_to(owner, MOST_OWNER_CHARS)
            ),
            None => self.spot.name.clone(),
        }
    }

    pub fn sample(name: &str, owner: Option<&str>, mark: Option<&str>) -> Self {
        Self {
            spot: Spot {
                name: name.to_string(),
                mark: mark.map(str::to_string),
                owner: owner.map(str::to_string),
                ..Spot::default()
            },
            owner: owner.map(str::to_string),
            mark: mark.map(str::to_string),
        }
    }
}

/// Recover a moved control only when its stable identity and current attributes agree.
pub fn marked(controls: &[Control], known: &ControlSummary) -> Again {
    let Some(known_mark) = known.mark.as_deref() else {
        return Again::Unknown;
    };
    controls
        .iter()
        .find(|control| {
            control.mark.as_deref() == Some(known_mark)
                && control.enabled
                && !control.is_offscreen
                && !control.area.is_empty()
                && (known.href.is_none() || known.href == control.href)
                && (control.owner.is_none()
                    || known.owner.is_none()
                    || known.owner == control.owner)
                && control.kind == known.kind
                && is_same_name(&known.name, &control.name)
        })
        .map_or(Again::Gone, |control| {
            Again::Here(Spot::from_control(control))
        })
}

/// All that are in view, from the top down.
pub fn fitting(controls: &[Control], which: &Which) -> Vec<One> {
    let wanted = |field: &Option<String>| field.as_deref().map(plain).filter(|it| !it.is_empty());
    let (name, kind, within) = (
        wanted(&which.name),
        wanted(&which.kind).filter(|kind| is_known_kind(kind) || kind == WRITTEN_KIND),
        wanted(&which.within),
    );
    if name.is_none() && kind.is_none() {
        return Vec::new();
    }
    let mut found: Vec<&Control> = controls
        .iter()
        .filter(|control| control.enabled && !matches!(control.kind.as_str(), "" | "page" | "text"))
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
    let one = |control: &Control| {
        let owner = controls
            .iter()
            .filter(|it| can_own(it) && owns(it, control))
            .min_by_key(|it| it.area.pixel_area())
            .map(|owner| owner.name.clone())
            .or_else(|| control.owner.clone());
        let mut spot = Spot::from_control(control);
        spot.owner = owner.clone();
        One {
            spot,
            owner,
            mark: control.mark.clone(),
        }
    };
    found.into_iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(name: &str, kind: &str, mark: Option<&str>, area: [i32; 4]) -> Control {
        let [left, top, width, height] = area;
        Control {
            name: name.to_string(),
            kind: kind.to_string(),
            area: Area {
                left,
                top,
                width,
                height,
            },
            enabled: true,
            mark: mark.map(str::to_string),
            ..Control::default()
        }
    }

    fn entries(names: &[&str]) -> Vec<Control> {
        let mut controls = Vec::new();
        for (at, name) in names.iter().enumerate() {
            let top = at as i32 * 50;
            let owner_mark = (100 + at).to_string();
            let keep_mark = (at + 1).to_string();
            let drop_mark = (at + 11).to_string();
            controls.push(control(name, "", Some(&owner_mark), [0, top, 500, 50]));
            controls.push(control(
                "Keep",
                "button",
                Some(&keep_mark),
                [10, top, 20, 20],
            ));
            controls.push(control(
                "Drop",
                "button",
                Some(&drop_mark),
                [40, top, 20, 20],
            ));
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
        let labels = |w: &Which| {
            fitting(&controls, w)
                .iter()
                .map(One::label)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&which("drop", "button", "north")),
            ["Drop in North, first", "Drop in North, third"]
        );
        assert_eq!(labels(&which("Keep", "", "")).len(), 3);
        assert!(labels(&which("Keep", "link", "")).is_empty());
        assert!(labels(&which("Kee", "", "")).is_empty());
        assert_eq!(labels(&which("Keep", "icon", "")).len(), 3);
        assert!(labels(&which("", "icon", "")).is_empty());
    }

    #[test]
    fn a_part_of_the_name_counts_only_when_no_name_is_equal() {
        let controls = [
            control("Lamp, small", "link", Some("1"), [0, 0, 90, 20]),
            control("Desk lamp", "link", Some("2"), [0, 30, 90, 20]),
            control("Contact", "link", Some("3"), [0, 60, 90, 20]),
        ];
        let names = |name: &str| -> Vec<String> {
            fitting(&controls, &which(name, "link", ""))
                .into_iter()
                .map(|one| one.spot.name)
                .collect()
        };
        assert_eq!(names("lamp"), ["Lamp, small", "Desk lamp"]);
        assert_eq!(names("desk lamp"), ["Desk lamp"]);
        assert_eq!(names("").len(), 3);
    }

    #[test]
    fn a_button_that_moved_up_is_not_the_one_that_was_there() {
        let shown = entries(&["First", "Second"]);
        let known = |mark: &str| ControlSummary {
            id: 1,
            name: "Drop".to_string(),
            kind: "button".to_string(),
            area: shown[2].area,
            mark: Some(mark.to_string()),
            has_namesake: true,
            actionable: true,
            ..ControlSummary::default()
        };
        let mut now = entries(&["Second"]);
        now[2].mark = Some("12".to_string());
        assert_eq!(marked(&now, &known("11")), Again::Gone);
        assert_eq!(
            marked(&now, &known("12")),
            Again::Here(Spot::from_control(&now[2]))
        );
        now[2].is_offscreen = true;
        assert_eq!(marked(&now, &known("12")), Again::Gone);
        now[2].is_offscreen = false;
        now[2].enabled = false;
        assert_eq!(marked(&now, &known("12")), Again::Gone);
    }

    #[test]
    fn a_reused_row_holds_another_thing() {
        let liked = One::sample("Like", Some("Entry by Ada, 5 likes"), Some("7"));
        assert!(liked.is(&One::sample(
            "Like",
            Some("Entry by Ada, 6 likes"),
            Some("7")
        )));
        assert!(!liked.is(&One::sample(
            "Like",
            Some("Notes of the harbour"),
            Some("7")
        )));
        assert!(!liked.is(&One::sample(
            "Like",
            Some("Entry by Ada, 5 likes"),
            Some("8")
        )));
    }
}
