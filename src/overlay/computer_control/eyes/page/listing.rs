//! What the model is told about the controls and windows on the screen: a
//! numbered list, short enough to go with every picture.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::selection::select;
use crate::overlay::computer_control::eyes::{Area, Control, Screen, Window, plain};

const MOST_NAME_CHARS: usize = 60;
const MOST_SUMMARY_NAME_CHARS: usize = 80;
const MOST_WINDOW_CHARS: usize = 120;
const MOST_WINDOWS: usize = 12;
const MOST_SNAPSHOT_WINDOWS: usize = 24;
const MOST_SNAPSHOT_TABS: usize = 24;
const MOST_SNAPSHOT_CONTROLS: usize = 200;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::overlay::computer_control) struct ControlSummary {
    pub id: u32,
    pub name: String,
    pub kind: &'static str,
    pub state: &'static str,
    pub focused: bool,
    pub actionable: bool,
    pub area: Area,
    pub x: i32,
    pub y: i32,
    pub mark: u64,
    /// Another control of its kind has the same name.
    pub has_namesake: bool,
    /// The entry that it belongs to, such as one of many posts.
    pub owner: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(in crate::overlay::computer_control) struct Snapshot {
    pub windows: Vec<String>,
    /// Those of `windows`, in the same order.
    pub handles: Vec<isize>,
    pub tabs: Vec<String>,
    pub controls: Vec<ControlSummary>,
    pub url: Option<String>,
    pub cursor: Option<(i32, i32)>,
    /// What the media players do now.
    pub media: Option<String>,
}

impl Snapshot {
    pub(super) fn id_for(&self, control: &Control) -> Option<u32> {
        if !control.enabled {
            return None;
        }
        let target = plain(&short_to(&control.name, MOST_SUMMARY_NAME_CHARS));
        self.controls
            .iter()
            .find(|c| c.kind == control.kind && c.area == control.area && plain(&c.name) == target)
            .map(|c| c.id)
    }
}

/// Build a structured desktop snapshot with deterministic 1-based `#id`s.
/// Controls printed in `notes` are numbered first and contiguously across every
/// listed kind (including in-page ARIA tabs inside a document area); remaining
/// enabled controls follow for `auto` goal ranking.
pub(in crate::overlay::computer_control::eyes) fn snapshot(
    screen: Screen,
    controls: &[Control],
    windows: &[Window],
    url: Option<String>,
) -> Snapshot {
    let mut win_order: Vec<&Window> = windows.iter().collect();
    if let Some(pos) = win_order.iter().position(|w| w.is_in_front()) {
        let front_win = win_order.remove(pos);
        win_order.insert(0, front_win);
    }
    let (win_list, handles) = win_order
        .into_iter()
        .take(MOST_SNAPSHOT_WINDOWS)
        .map(|w| (w.title.clone(), w.handle_raw()))
        .unzip();
    let page_areas: Vec<Area> = controls
        .iter()
        .filter(|c| c.kind == "page")
        .map(|c| c.area)
        .collect();
    let is_in_page_tab = |c: &Control| {
        c.kind == "tab" && page_areas.iter().any(|area| area.contains(c.area.center()))
    };
    let tabs: Vec<String> = controls
        .iter()
        .filter(|c| c.kind == "tab" && !is_in_page_tab(c) && !c.name.trim().is_empty())
        .take(MOST_SNAPSHOT_TABS)
        .map(|c| {
            if c.state == "selected" {
                format!("{} (active)", c.name)
            } else {
                c.name.clone()
            }
        })
        .collect();
    let is_interactive = |c: &Control| {
        c.enabled
            && !c.name.trim().is_empty()
            && !matches!(c.kind, "" | "page" | "text")
            && (c.kind != "tab" || is_in_page_tab(c))
    };
    let mut order: Vec<&Control> = controls.iter().filter(|c| !c.kind.is_empty()).collect();
    order.sort_by_key(|c| c.rank);

    let mut ctrls = Vec::new();
    let mut seen_exact = HashSet::new();
    let mut seen_coarse = HashSet::new();
    let mut push_ctrl = |c: &Control, owner: Option<&Control>, exact_only: bool| {
        if ctrls.len() >= MOST_SNAPSHOT_CONTROLS {
            return;
        }
        let name = short_to(&c.name, MOST_SUMMARY_NAME_CHARS);
        let key_name = plain(&name);
        let (x, y) = screen.to_model(c.area.center());
        if !seen_exact.insert((c.kind, key_name.clone(), c.area)) {
            return;
        }
        if !exact_only && !seen_coarse.insert((c.kind, key_name.clone(), x / 8, y / 8)) {
            return;
        }
        if exact_only {
            seen_coarse.insert((c.kind, key_name, x / 8, y / 8));
        }
        ctrls.push(ControlSummary {
            id: (ctrls.len() + 1) as u32,
            name,
            kind: c.kind,
            state: c.state,
            focused: c.focused,
            actionable: c.actionable,
            area: c.area,
            x,
            y,
            mark: c.mark,
            has_namesake: controls
                .iter()
                .any(|other| other.kind == c.kind && other.name == c.name && other.mark != c.mark),
            owner: owner.map(|owner| short_to(&owner.name, MOST_NAME_CHARS)),
        });
    };

    // Stage A: number every enabled interactive control printed in `notes` first.
    for section in &select(controls).sections {
        for c in section.controls.iter().filter(|c| is_interactive(c)) {
            push_ctrl(c, section.owner, true);
        }
    }
    // Stage B: append remaining enabled controls so `auto` can rank deep page items.
    for c in order {
        if is_interactive(c) {
            push_ctrl(c, None, false);
        }
    }
    Snapshot {
        windows: win_list,
        handles,
        tabs,
        controls: ctrls,
        url,
        cursor: None,
        media: None,
    }
}

/// When multiple enabled text fields or dropdowns share a name (for example a
/// sticky header overlaying a scrolled-away search bar), hit-test only those
/// colliding candidates and drop any occluded sibling while keeping all exposed
/// ones (or all candidates if none hit-test directly).
pub(in crate::overlay::computer_control::eyes) fn drop_occluded_duplicate_fields(
    controls: &mut Vec<Control>,
    mut is_exposed: impl FnMut(&Control) -> bool,
) {
    let mut groups: std::collections::HashMap<(&'static str, String), Vec<usize>> =
        std::collections::HashMap::new();
    for (index, control) in controls.iter().enumerate() {
        if control.enabled && matches!(control.kind, "text field" | "dropdown") {
            let key = plain(&control.name);
            if !key.is_empty() {
                groups.entry((control.kind, key)).or_default().push(index);
            }
        }
    }
    let mut drop_flags = vec![false; controls.len()];
    for indices in groups.into_values().filter(|g| g.len() >= 2) {
        let exposed: Vec<bool> = indices.iter().map(|&i| is_exposed(&controls[i])).collect();
        if exposed.iter().any(|&v| v) && exposed.iter().any(|&v| !v) {
            for (index, vis) in indices.into_iter().zip(exposed) {
                if !vis {
                    drop_flags[index] = true;
                }
            }
        }
    }
    let mut i = 0;
    controls.retain(|_| {
        let keep = !drop_flags[i];
        i += 1;
        keep
    });
}

impl std::fmt::Debug for ControlSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "#{} {} {:?} {},{}",
            self.id, self.kind, self.name, self.x, self.y
        )
    }
}

/// Cut behind a word, where the writing has spaces: a part of a word is found
/// nowhere on the screen.
pub(in crate::overlay::computer_control::eyes) fn short_to(name: &str, max: usize) -> String {
    let Some((end, next)) = name.char_indices().nth(max) else {
        return name.to_string();
    };
    let kept = &name[..end];
    let whole_words = match kept.rfind(char::is_whitespace) {
        Some(gap) if !next.is_whitespace() && gap * 2 >= end => &kept[..gap],
        _ => kept,
    };
    format!("{}…", whole_words.trim_end())
}

/// Whether `asked` is `name`, perhaps only as far as the model was shown it.
pub(in crate::overlay::computer_control) fn is_same_name(asked: &str, name: &str) -> bool {
    let asked = plain(asked);
    asked == plain(name)
        || [MOST_NAME_CHARS, MOST_SUMMARY_NAME_CHARS]
            .iter()
            .any(|&max| name.chars().count() > max && asked == plain(&short_to(name, max)))
}

pub(in crate::overlay::computer_control::eyes) fn listed(
    control: &Control,
    screen: Screen,
) -> String {
    listed_with_id(control, screen, None)
}

fn listed_with_id(control: &Control, screen: Screen, id: Option<u32>) -> String {
    let (x, y) = screen.to_model(control.area.center());
    let mut text = match id {
        Some(id) => format!(
            "#{id} {:?} {x},{y}",
            short_to(&control.name, MOST_NAME_CHARS)
        ),
        None => format!("{:?} {x},{y}", short_to(&control.name, MOST_NAME_CHARS)),
    };
    if !control.state.is_empty() {
        let _ = write!(text, " {}", control.state);
    }
    if control.focused {
        text.push_str(" focused");
    }
    if !control.enabled {
        text.push_str(" disabled");
    }
    text
}

/// What a group of controls belongs to, with all of its place.
fn owner_with_edges(owner: &Control, screen: Screen) -> String {
    let name = short_to(&owner.name, MOST_SUMMARY_NAME_CHARS);
    let (left, top) = screen.to_model((owner.area.left, owner.area.top));
    let end = (
        owner.area.left + owner.area.width,
        owner.area.top + owner.area.height,
    );
    let (right, bottom) = screen.to_model(end);
    format!("{name:?} from {left},{top} to {right},{bottom}")
}

/// The text that goes with a picture.
pub(in crate::overlay::computer_control::eyes) fn notes(
    screen: Screen,
    controls: &[Control],
    windows: &[Window],
    url: Option<&str>,
    snapshot: &Snapshot,
) -> String {
    let mut text = String::new();
    if screen.count > 1 {
        let _ = writeln!(
            text,
            "Screen {} of {}: {}x{} px (0..1000 coords).",
            screen.number, screen.count, screen.area.width, screen.area.height
        );
    } else {
        let _ = writeln!(
            text,
            "Screen: {}x{} px (0..1000 coords).",
            screen.area.width, screen.area.height
        );
    }
    let titles: Vec<String> = windows
        .iter()
        .take(MOST_WINDOWS)
        .map(|w| {
            let tag = if w.is_in_front() { " (in front)" } else { "" };
            format!("{:?}{tag}", short_to(&w.title, MOST_WINDOW_CHARS))
        })
        .collect();
    if !titles.is_empty() {
        let _ = writeln!(text, "Open windows: {}", titles.join("; "));
    }
    if let Some(url) = url {
        let _ = writeln!(text, "URL: {url}");
    }
    if let Some((cx, cy)) = snapshot.cursor {
        let _ = writeln!(text, "Cursor: {cx},{cy}");
    }
    if let Some(media) = &snapshot.media {
        let _ = writeln!(text, "Media, as reported by Windows: {media}");
    }
    if let Some(overlays) = crate::overlay::computer_control::stage::active_summary() {
        let _ = writeln!(text, "Overlays on screen: {overlays}");
    }
    let selection = select(controls);
    for section in &selection.sections {
        if let Some(owner) = section.owner {
            let _ = writeln!(text, "In {}:", owner_with_edges(owner, screen));
        }
        let indent = if section.owner.is_some() { "  " } else { "" };
        for group in section.controls.chunk_by(|a, b| a.kind == b.kind) {
            let names: Vec<String> = group
                .iter()
                .map(|c| listed_with_id(c, screen, snapshot.id_for(c)))
                .collect();
            let _ = writeln!(text, "{indent}{}: {}", group[0].kind, names.join("; "));
        }
    }
    if !selection.is_complete {
        text.push_str("More controls are visible in the picture; name them as you see them.\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_behind_a_word_and_still_known() {
        let name = "Quarterly report about the northern warehouses and their deliveries in autumn";
        let shown = short_to(name, 60);
        assert_eq!(
            shown,
            "Quarterly report about the northern warehouses and their…"
        );
        assert!(is_same_name(&shown, name));
        assert!(is_same_name(shown.trim_end_matches('…'), name));
        assert!(!is_same_name("Quarterly report", name));
        assert_eq!(short_to("Save as", 60), "Save as");
        // Without spaces there is no better place to cut.
        assert_eq!(short_to(&"가".repeat(70), 60).chars().count(), 61);
        assert_eq!(short_to("one two", 3), "one…");
    }

    #[test]
    fn snapshot_numbers_listed_kinds_contiguously_and_separates_in_page_tabs() {
        let screen = Screen {
            area: Area {
                left: 0,
                top: 0,
                width: 1000,
                height: 1000,
            },
            number: 1,
            count: 1,
        };
        let make = |name: &str, kind: &'static str, rank: usize, left: i32, top: i32| Control {
            name: name.to_string(),
            kind,
            rank,
            area: Area {
                left,
                top,
                width: 40,
                height: 20,
            },
            enabled: true,
            ..Control::default()
        };
        let mut controls = vec![
            make("Window Tab", "tab", 0, 40, 10),
            make("Section Tab", "tab", 0, 400, 150),
            Control {
                name: "Document".to_string(),
                kind: "page",
                rank: 11,
                area: Area {
                    left: 0,
                    top: 100,
                    width: 1000,
                    height: 900,
                },
                enabled: true,
                ..Control::default()
            },
        ];
        for i in 0..40 {
            controls.push(make(&format!("Btn {i}"), "button", 3, i * 20, 40));
        }
        // Two distinct controls sharing identical bounds must never share one #id.
        controls[3].area = controls[4].area;
        for i in 0..3 {
            controls.push(make(&format!("Link {i}"), "link", 5, i * 30, 300));
        }
        let snap = snapshot(screen, &controls, &[], None);
        let text = notes(screen, &controls, &[], None, &snap);
        assert_eq!(snap.tabs, vec!["Window Tab".to_string()]);
        assert!(text.contains("#1 \"Section Tab\""), "{text}");
        assert!(!text.contains("#1 \"Window Tab\""), "{text}");
        // The page comes before the buttons around it.
        assert!(text.contains("#2 \"Link 0\""), "{text}");
        assert!(text.contains("#4 \"Link 2\""), "{text}");
        assert!(text.contains("#5 \"Btn 0\""), "{text}");
        assert!(text.contains("#6 \"Btn 1\""), "{text}");
        assert!(snap.controls.iter().any(|c| c.name == "Btn 35"));
    }

    #[test]
    fn occluded_duplicate_input_fields_are_dropped_when_an_exposed_sibling_exists() {
        let make = |name: &str, left: i32| Control {
            name: name.to_string(),
            kind: "text field",
            rank: 1,
            area: Area {
                left,
                top: 20,
                width: 80,
                height: 24,
            },
            enabled: true,
            ..Control::default()
        };
        let mut controls = vec![
            make("Search", 800),
            make("Search", 500),
            make("Filter", 200),
            make("Filter", 300),
        ];
        drop_occluded_duplicate_fields(&mut controls, |c| c.area.left == 500);
        let lefts: Vec<(&str, i32)> = controls
            .iter()
            .map(|c| (c.name.as_str(), c.area.left))
            .collect();
        assert_eq!(lefts, [("Search", 500), ("Filter", 200), ("Filter", 300)]);
    }
}
