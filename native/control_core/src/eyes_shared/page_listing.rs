//! What the model is told about the controls and windows on the screen: a
//! numbered list, short enough to go with every picture.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::matching::plain;
use super::page_selection::select;
use crate::types::{Area, Control, ControlSummary, Screen, Snapshot, TabSummary, WindowSummary};

const MOST_NAME_CHARS: usize = 60;
const MOST_SUMMARY_NAME_CHARS: usize = 80;
const MOST_WINDOW_CHARS: usize = 120;
const MOST_WINDOWS: usize = 12;
const MOST_SNAPSHOT_WINDOWS: usize = 24;
const MOST_SNAPSHOT_TABS: usize = 24;
const MOST_SNAPSHOT_CONTROLS: usize = 200;

/// Find the 1-based `#id` assigned to `control` in `snapshot`.
pub fn id_for(snapshot: &Snapshot, control: &Control) -> Option<usize> {
    if !control.enabled {
        return None;
    }
    let target = plain(&short_to(&control.name, MOST_SUMMARY_NAME_CHARS));
    snapshot
        .controls
        .iter()
        .find(|c| c.kind == control.kind && c.area == control.area && plain(&c.name) == target)
        .map(|c| c.id)
}

/// Build a structured desktop snapshot with deterministic 1-based `#id`s.
/// Controls printed in `notes` are numbered first and contiguously across every
/// listed kind (including in-page ARIA tabs inside a document area); remaining
/// enabled controls follow for `auto` goal ranking.
pub fn snapshot(
    screen: Screen,
    controls: &[Control],
    windows: &[WindowSummary],
    url: Option<String>,
) -> Snapshot {
    let mut win_order: Vec<&WindowSummary> = windows.iter().collect();
    if let Some(pos) = win_order.iter().position(|w| w.in_front) {
        let front_win = win_order.remove(pos);
        win_order.insert(0, front_win);
    }
    let front_handle = win_order.first().map(|w| w.handle).unwrap_or(0);
    let ordered_windows: Vec<WindowSummary> = win_order
        .into_iter()
        .take(MOST_SNAPSHOT_WINDOWS)
        .cloned()
        .collect();
    let handles: Vec<u64> = ordered_windows.iter().map(|w| w.handle).collect();

    let page_areas: Vec<Area> = controls
        .iter()
        .filter(|c| c.kind == "page")
        .map(|c| c.area)
        .collect();
    let is_in_page_tab = |c: &Control| {
        c.kind == "tab" && page_areas.iter().any(|area| area.contains(c.area.center()))
    };
    let tabs: Vec<TabSummary> = controls
        .iter()
        .filter(|c| c.kind == "tab" && !is_in_page_tab(c) && !c.name.trim().is_empty())
        .take(MOST_SNAPSHOT_TABS)
        .map(|c| TabSummary {
            title: c.name.clone(),
            selected: c.selected || c.state == "selected",
            owner_handle: front_handle,
        })
        .collect();
    let is_interactive = |c: &Control| {
        c.enabled
            && !c.name.trim().is_empty()
            && !matches!(c.kind.as_str(), "" | "page" | "text")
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
        if !seen_exact.insert((c.kind.clone(), key_name.clone(), c.area)) {
            return;
        }
        if !exact_only && !seen_coarse.insert((c.kind.clone(), key_name.clone(), x / 8, y / 8)) {
            return;
        }
        if exact_only {
            seen_coarse.insert((c.kind.clone(), key_name, x / 8, y / 8));
        }
        let owner_name = owner
            .map(|o| short_to(&o.name, MOST_NAME_CHARS))
            .or_else(|| c.owner.as_deref().map(|o| short_to(o, MOST_NAME_CHARS)));
        ctrls.push(ControlSummary {
            id: ctrls.len() + 1,
            kind: c.kind.clone(),
            name,
            area: c.area,
            owner: owner_name,
            mark: c.mark.clone(),
            href: c.href.clone(),
            actionable: c.actionable,
            editable: c.editable,
            selected: c.selected || c.state == "selected",
            is_offscreen: c.is_offscreen,
            state: c.state.clone(),
            focused: c.focused,
            x,
            y,
            has_namesake: controls
                .iter()
                .any(|other| other.kind == c.kind && other.name == c.name && other.mark != c.mark),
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
        windows: ordered_windows,
        handles,
        tabs,
        controls: ctrls,
        url,
        cursor: None,
        media: None,
        overlays: None,
    }
}

/// When multiple enabled text fields or dropdowns share a name (for example a
/// sticky header overlaying a scrolled-away search bar), hit-test only those
/// colliding candidates and drop any occluded sibling while keeping all exposed
/// ones (or all candidates if none hit-test directly).
pub fn drop_occluded_duplicate_fields(
    controls: &mut Vec<Control>,
    mut is_exposed: impl FnMut(&Control) -> bool,
) {
    let mut groups: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (index, control) in controls.iter().enumerate() {
        if control.enabled && matches!(control.kind.as_str(), "text field" | "dropdown") {
            let key = plain(&control.name);
            if !key.is_empty() {
                groups
                    .entry((control.kind.clone(), key))
                    .or_default()
                    .push(index);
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

/// Cut behind a word, where the writing has spaces: a part of a word is found
/// nowhere on the screen.
pub fn short_to(name: &str, max: usize) -> String {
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
pub fn is_same_name(asked: &str, name: &str) -> bool {
    let asked = plain(asked);
    asked == plain(name)
        || [MOST_NAME_CHARS, MOST_SUMMARY_NAME_CHARS]
            .iter()
            .any(|&max| name.chars().count() > max && asked == plain(&short_to(name, max)))
}

pub fn listed(control: &Control, screen: Screen) -> String {
    listed_with_id(control, screen, None)
}

fn listed_with_id(control: &Control, screen: Screen, id: Option<usize>) -> String {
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
    let (right, bottom) = screen.to_model((owner.area.right(), owner.area.bottom()));
    format!("{name:?} from {left},{top} to {right},{bottom}")
}

/// The text that goes with a picture.
pub fn notes(
    screen: Screen,
    controls: &[Control],
    windows: &[WindowSummary],
    url: Option<&str>,
    snapshot: &Snapshot,
    host_label: &str,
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
            let tag = if w.in_front { " (in front)" } else { "" };
            let title = short_to(&w.title, MOST_WINDOW_CHARS);
            match &w.reference {
                Some(reference) => {
                    let state = if w.minimized { " (minimized)" } else { tag };
                    format!("{reference} {title:?}{state}")
                }
                None => format!("{title:?}{tag}"),
            }
        })
        .collect();
    if !titles.is_empty() {
        let _ = writeln!(text, "Open windows: {}", titles.join("; "));
        if windows.iter().any(|w| w.reference.is_some()) {
            text.push_str("Use the listed window reference in switch_to text or the tab owner window field. Reuse an existing window when it matches.\n");
        }
    }
    if let Some(url) = url {
        let _ = writeln!(text, "URL: {url}");
    }
    if let Some((cx, cy)) = snapshot.cursor {
        let _ = writeln!(text, "Cursor: {cx},{cy}");
    }
    if let Some(media) = &snapshot.media {
        let _ = writeln!(text, "Media, as reported by {host_label}: {media}");
    }
    if let Some(overlays) = &snapshot.overlays {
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
                .map(|c| listed_with_id(c, screen, id_for(snapshot, c)))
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
        let make = |name: &str, kind: &str, rank: usize, left: i32, top: i32| Control {
            name: name.to_string(),
            kind: kind.to_string(),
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
                kind: "page".to_string(),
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
        controls[3].area = controls[4].area;
        for i in 0..3 {
            controls.push(make(&format!("Link {i}"), "link", 5, i * 30, 300));
        }
        let snap = snapshot(screen, &controls, &[], None);
        let text = notes(screen, &controls, &[], None, &snap, "system");
        assert_eq!(snap.tabs.len(), 1);
        assert_eq!(snap.tabs[0].title, "Window Tab");
        assert!(text.contains("#1 \"Section Tab\""), "{text}");
        assert!(!text.contains("#1 \"Window Tab\""), "{text}");
        assert!(text.contains("#2 \"Link 0\""), "{text}");
        assert!(text.contains("#4 \"Link 2\""), "{text}");
        assert!(text.contains("#5 \"Btn 0\""), "{text}");
        assert!(snap.controls.iter().any(|c| c.name == "Btn 35"));
    }

    #[test]
    fn occluded_duplicate_input_fields_are_dropped_when_an_exposed_sibling_exists() {
        let make = |name: &str, left: i32| Control {
            name: name.to_string(),
            kind: "text field".to_string(),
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
