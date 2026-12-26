//! Which controls the model is told about, and in what order.
//!
//! What a page or a program holds comes first. The buttons of the browser
//! around it are many and nearly always the same, and once took so much room
//! that no button of the page itself was named. Controls that belong to one
//! entry of a list, such as a post, stand together under its name: many entries
//! have the same buttons, and a picture alone does not say whose they are.

use crate::types::{Area, Control};

/// Kind label assigned to OCR-derived text not backed by an accessibility node.
pub const WRITTEN_KIND: &str = "written";

const KNOWN_KINDS: [&str; 18] = [
    "tab",
    "text field",
    "dropdown",
    "button",
    "link",
    "checkbox",
    "option",
    "slider",
    "number field",
    "menu item",
    "page",
    "tree item",
    "list item",
    "row",
    "column header",
    "item",
    "picture",
    "text",
];

const MOST_LISTED: usize = 120;
const MOST_PER_KIND: usize = 40;
/// Beside the controls, or a full page would leave no room for them.
const MOST_WRITTEN: usize = 40;
const MOST_IN_FRAME: usize = 40;
const MOST_IN_FRAME_PER_KIND: usize = 12;
/// Tabs are what people ask for by name.
const MOST_TABS: usize = 24;
/// An owner of less than this is only a control with something inside.
const LEAST_OWNED: usize = 2;

pub fn is_known_kind(word: &str) -> bool {
    KNOWN_KINDS.contains(&word)
}

pub struct Section<'a> {
    pub owner: Option<&'a Control>,
    pub controls: Vec<&'a Control>,
}

pub struct Selection<'a> {
    pub sections: Vec<Section<'a>>,
    pub is_complete: bool,
}

/// `controls` holds the owners too. They have no kind.
pub fn select(controls: &[Control]) -> Selection<'_> {
    let pages: Vec<Area> = controls
        .iter()
        .filter(|control| control.kind == "page")
        .map(|control| control.area)
        .collect();
    let mut all: Vec<&Control> = controls
        .iter()
        .filter(|control| !control.kind.is_empty())
        .collect();
    all.sort_by_key(|control| control.rank);
    let count = all.len();
    let is_in_page = |control: &&Control| {
        pages.is_empty()
            || pages
                .iter()
                .any(|page| page.contains(control.area.center()))
    };
    let (written, all): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|control| control.kind == WRITTEN_KIND);
    let (inside, frame): (Vec<_>, Vec<_>) = all.into_iter().partition(is_in_page);
    let mut inside = first_of_each_kind(inside, MOST_LISTED, |_| MOST_PER_KIND);
    inside.extend(written.into_iter().take(MOST_WRITTEN));
    let frame = first_of_each_kind(frame, MOST_IN_FRAME, |kind| match kind {
        "tab" => MOST_TABS,
        _ => MOST_IN_FRAME_PER_KIND,
    });
    let is_complete = inside.len() + frame.len() == count;
    let mut sections = by_owner(inside, controls);
    sections.push(Section {
        owner: None,
        controls: frame,
    });
    sections.retain(|section| !section.controls.is_empty());
    Selection {
        sections,
        is_complete,
    }
}

fn first_of_each_kind(
    controls: Vec<&Control>,
    most: usize,
    most_of: impl Fn(&str) -> usize,
) -> Vec<&Control> {
    let mut left = most;
    let mut first = Vec::new();
    for group in controls.chunk_by(|one, other| one.kind == other.kind) {
        let take = group.len().min(most_of(&group[0].kind)).min(left);
        left -= take;
        first.extend_from_slice(&group[..take]);
    }
    first
}

/// First what belongs to nothing, then the owners from the top down.
fn by_owner<'a>(listed: Vec<&'a Control>, controls: &'a [Control]) -> Vec<Section<'a>> {
    let mut owners: Vec<&Control> = controls.iter().filter(|it| can_own(it)).collect();
    owners.retain(|owner| {
        let owned = listed.iter().filter(|control| owns(owner, control));
        owned.take(LEAST_OWNED).count() == LEAST_OWNED
    });
    owners.sort_by_key(|owner| (owner.area.top, owner.area.left));
    let size = |control: &Control| control.area.pixel_area();
    let owner_of = |control: &Control| {
        (0..owners.len())
            .filter(|&at| owns(owners[at], control))
            .min_by_key(|&at| size(owners[at]))
    };
    let mut free = Vec::new();
    let mut owned = vec![Vec::new(); owners.len()];
    for control in listed {
        match owner_of(control) {
            Some(at) => owned[at].push(control),
            None => free.push(control),
        }
    }
    let sections = owners.into_iter().zip(owned).map(|(owner, controls)| {
        let owner = Some(owner);
        Section { owner, controls }
    });
    std::iter::once(Section {
        owner: None,
        controls: free,
    })
    .chain(sections)
    .collect()
}

pub fn can_own(control: &Control) -> bool {
    matches!(
        control.kind.as_str(),
        "" | "list item" | "row" | "tree item"
    ) && !control.name.is_empty()
}

pub fn owns(owner: &Control, control: &Control) -> bool {
    owner.area != control.area && control.area.clipped_to(owner.area) == control.area
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(name: &str, kind: &str, area: [i32; 4]) -> Control {
        let [left, top, width, height] = area;
        let kinds = ["tab", "text field", "button", "link", "page", "list item"];
        Control {
            name: name.to_string(),
            kind: kind.to_string(),
            rank: kinds.iter().position(|it| *it == kind).unwrap_or(99),
            area: Area {
                left,
                top,
                width,
                height,
            },
            enabled: true,
            ..Control::default()
        }
    }

    fn names<'a>(section: &Section<'a>) -> Vec<&'a str> {
        section.controls.iter().map(|it| it.name.as_str()).collect()
    }

    #[test]
    fn the_buttons_around_a_page_never_crowd_out_its_own() {
        let mut controls = vec![control("Page", "page", [0, 100, 1000, 900])];
        for at in 0..60 {
            controls.push(control(&format!("Frame {at}"), "button", [at, 40, 10, 10]));
        }
        for at in 0..30 {
            controls.push(control(&format!("Own {at}"), "button", [at * 9, 500, 8, 8]));
        }
        let selection = select(&controls);
        let listed: Vec<&str> = selection
            .sections
            .iter()
            .flat_map(|section| &section.controls)
            .map(|it| it.name.as_str())
            .collect();
        assert_eq!(listed[0], "Own 0");
        let count = |start| listed.iter().filter(|name| name.starts_with(start)).count();
        assert_eq!((count("Own"), count("Frame")), (30, MOST_IN_FRAME_PER_KIND));
        assert!(!selection.is_complete);
    }

    #[test]
    fn equal_buttons_stand_under_what_they_belong_to() {
        let mut controls = vec![
            control("Second entry", "", [100, 300, 400, 200]),
            control("First entry", "", [100, 100, 400, 200]),
            control("Everything", "list item", [100, 100, 400, 400]),
            control("Search", "text field", [600, 100, 100, 20]),
        ];
        for top in [120, 320] {
            controls.push(control("Reply", "button", [120, top, 20, 20]));
            controls.push(control("Like", "button", [160, top, 20, 20]));
        }
        let selection = select(&controls);
        assert!(selection.is_complete);
        let owners: Vec<Option<&str>> = selection
            .sections
            .iter()
            .map(|section| section.owner.map(|owner| owner.name.as_str()))
            .collect();
        assert_eq!(owners, [None, Some("First entry"), Some("Second entry")]);
        assert_eq!(names(&selection.sections[0]), ["Search", "Everything"]);
        assert_eq!(names(&selection.sections[1]), ["Reply", "Like"]);
        assert_eq!(selection.sections[1].controls[0].area.top, 120);
    }

    #[test]
    fn a_button_with_words_on_it_is_no_owner() {
        let controls = [
            control("Send", "", [100, 100, 80, 30]),
            control("Send", "button", [105, 105, 60, 20]),
        ];
        let selection = select(&controls);
        assert_eq!(selection.sections.len(), 1);
        assert!(selection.sections[0].owner.is_none());
    }
}
