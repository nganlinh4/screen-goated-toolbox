//! Finding the control the model means from the name it read on the screen.

use super::names::Control;

/// Below this a name is only loosely related, and the picture position wins.
const GOOD_ENOUGH: f64 = 45.0;
/// Two candidates closer than this are equally good.
const TIE: f64 = 0.5;
/// How much a full screen of distance from the hint counts against a match.
const DISTANCE_WEIGHT: f64 = 0.04;
const DISTANCE_CAP: f64 = 400.0;

#[derive(Debug, PartialEq)]
pub(in crate::overlay::computer_control) enum Match {
    One(usize),
    /// Several controls carry this name and nothing tells them apart.
    Several(Vec<usize>),
    None,
}

/// Lowercase words only: menus append shortcuts after a tab, and ellipses,
/// access-key marks and invisible characters are not part of the name.
pub(in crate::overlay::computer_control) fn plain(name: &str) -> String {
    let name = name.split('\t').next().unwrap_or_default();
    let mut out = String::with_capacity(name.len());
    let mut gap = false;
    for character in name.chars() {
        if character.is_alphanumeric() || (!character.is_ascii() && !is_filler(character)) {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.extend(character.to_lowercase());
        } else if character != '&' && !is_invisible(character) {
            gap = true;
        }
    }
    out
}

fn is_filler(character: char) -> bool {
    character.is_whitespace()
        || is_invisible(character)
        || matches!(
            character,
            '…' | '·' | '•' | '–' | '—' | '“' | '”' | '’' | '、' | '。'
        )
        || is_private_glyph(character)
}

fn is_invisible(character: char) -> bool {
    matches!(character, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// Icon fonts put their pictures in the private use area.
fn is_private_glyph(character: char) -> bool {
    matches!(character, '\u{e000}'..='\u{f8ff}')
}

/// How well `name` fits `wanted`, both already [`plain`]; 100 is the same name.
pub(in crate::overlay::computer_control) fn likeness(wanted: &str, name: &str) -> f64 {
    if wanted.is_empty() || name.is_empty() {
        return 0.0;
    }
    if wanted == name {
        return 100.0;
    }
    let longer = wanted.chars().count().max(name.chars().count()) as f64;
    let shorter = wanted.chars().count().min(name.chars().count()) as f64;
    let coverage = shorter / longer;
    if whole_word_prefix(name, wanted) || whole_word_prefix(wanted, name) {
        return 72.0 + 20.0 * coverage;
    }
    if at_a_word(name, wanted)
        || (shorter >= 3.0 && at_a_word(wanted, name))
        || has_one_word_more(wanted, name)
    {
        return 48.0 + 24.0 * coverage;
    }
    let wanted_words: Vec<&str> = wanted.split(' ').collect();
    let name_words: Vec<&str> = name.split(' ').collect();
    let shared = wanted_words
        .iter()
        .filter(|word| name_words.contains(word))
        .count() as f64;
    let share = shared / wanted_words.len().max(name_words.len()) as f64;
    if share >= 0.5 { 70.0 * share } else { 0.0 }
}

/// The longer name may include the control type.
fn has_one_word_more(wanted: &str, name: &str) -> bool {
    wanted.split_once(' ').is_some_and(|(_, rest)| rest == name)
        || wanted
            .rsplit_once(' ')
            .is_some_and(|(rest, _)| rest == name)
}

/// Respect word boundaries where the writing system uses spaces.
fn at_a_word(text: &str, part: &str) -> bool {
    text.match_indices(part)
        .any(|(at, _)| !is_inside_a_word(&text[..at], part))
}

/// The same, and it ends with a word too: "delete" is not in "deleted items".
pub(super) fn has_words(text: &str, part: &str) -> bool {
    text.match_indices(part).any(|(at, _)| {
        !is_inside_a_word(&text[..at], part) && !is_inside_a_word(part, &text[at + part.len()..])
    })
}

/// Whether one word goes on from `before` to `after`.
fn is_inside_a_word(before: &str, after: &str) -> bool {
    let is_letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    is_letter(before.chars().next_back()) && is_letter(after.chars().next())
}

fn whole_word_prefix(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// True when `full` begins with the complete multi-character or multi-word
/// title `wanted` (for example an accessible link whose label appends metadata).
pub(in crate::overlay::computer_control) fn is_titled_prefix(full: &str, wanted: &str) -> bool {
    if wanted.is_empty() || full.is_empty() {
        return false;
    }
    let long_enough = wanted.chars().count() >= 4 || wanted.contains(' ');
    long_enough && whole_word_prefix(full, wanted)
}

/// Pick the control named `wanted`. `hint` is where the model saw it, in the
/// same units as `place`, and separates equal names.
pub(in crate::overlay::computer_control) fn pick(
    controls: &[Control],
    wanted: &str,
    hint: Option<(f64, f64)>,
    place: impl Fn(&Control) -> (f64, f64),
) -> Match {
    let wanted = plain(wanted);
    let mut scored: Vec<(f64, usize)> = controls
        .iter()
        .enumerate()
        .filter_map(|(index, control)| {
            let mut score = likeness(&wanted, &plain(&control.name));
            if score < GOOD_ENOUGH {
                return None;
            }
            if !control.enabled {
                score -= 25.0;
            }
            if let Some((x, y)) = hint {
                let (cx, cy) = place(control);
                let distance = (cx - x).hypot(cy - y).min(DISTANCE_CAP);
                score -= distance * DISTANCE_WEIGHT;
            }
            Some((score, index))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let Some(&(best, first)) = scored.first() else {
        return Match::None;
    };
    let equal: Vec<usize> = scored
        .iter()
        .take_while(|(score, _)| best - score < TIE)
        .map(|(_, index)| *index)
        .collect();
    if equal.len() == 1 || hint.is_some() || same_spot(controls, &equal) {
        Match::One(first)
    } else {
        Match::Several(equal)
    }
}

/// A button and the label inside it often share one name and one place.
fn same_spot(controls: &[Control], indexes: &[usize]) -> bool {
    let first = controls[indexes[0]].area;
    indexes.iter().all(|&index| {
        let area = controls[index].area;
        first.contains(area.center()) || area.contains(first.center())
    })
}

#[cfg(test)]
mod tests {
    use super::super::capture::Area;
    use super::*;

    fn control(name: &str, x: i32, y: i32) -> Control {
        Control {
            name: name.to_string(),
            area: Area {
                left: x - 10,
                top: y - 10,
                width: 20,
                height: 20,
            },
            enabled: true,
            ..Control::default()
        }
    }

    fn center(control: &Control) -> (f64, f64) {
        let (x, y) = control.area.center();
        (f64::from(x), f64::from(y))
    }

    fn find(controls: &[Control], wanted: &str, hint: Option<(f64, f64)>) -> Match {
        pick(controls, wanted, hint, center)
    }

    #[test]
    fn the_exact_name_beats_a_nearer_similar_one() {
        let controls = [control("Playback", 40, 90), control("Play", 40, 960)];
        assert_eq!(find(&controls, "Play", Some((40.0, 90.0))), Match::One(1));
        assert_eq!(find(&controls, "play", None), Match::One(1));
    }

    #[test]
    fn shortcuts_access_keys_and_ellipses_do_not_matter() {
        let controls = [control("Save &As…\tCtrl+Shift+S", 10, 10)];
        assert_eq!(find(&controls, "Save as", None), Match::One(0));
    }

    #[test]
    fn names_work_in_any_script() {
        let controls = [control("보내기", 10, 10), control("Gửi tin nhắn", 90, 10)];
        assert_eq!(find(&controls, "보내기", None), Match::One(0));
        assert_eq!(find(&controls, "gửi", None), Match::One(1));
    }

    #[test]
    fn equal_names_need_a_position() {
        let controls = [control("Delete", 100, 100), control("Delete", 100, 400)];
        assert_eq!(find(&controls, "Delete", None), Match::Several(vec![0, 1]));
        assert_eq!(
            find(&controls, "Delete", Some((110.0, 390.0))),
            Match::One(1)
        );
    }

    #[test]
    fn a_label_inside_its_button_is_not_a_second_target() {
        let mut outer = control("Compose", 100, 100);
        outer.area.width = 200;
        let controls = [outer, control("Compose", 110, 100)];
        assert_eq!(find(&controls, "Compose", None), Match::One(0));
    }

    #[test]
    fn whole_words_end_where_the_name_goes_on() {
        assert!(has_words("move to trash", "trash") && has_words("delete, forever", "delete"));
        assert!(!has_words("deleted items", "delete") && !has_words("undelete", "delete"));
        assert!(has_words("파일을 삭제", "파일"));
    }

    #[test]
    fn a_kind_word_does_not_hide_a_short_name() {
        let controls = [control("B", 60, 10), control("B3", 50, 50)];
        assert_eq!(
            find(&controls, "Cell B3", Some((60.0, 12.0))),
            Match::One(1)
        );
        assert_eq!(find(&controls, "Save as a B", None), Match::None);
    }

    #[test]
    fn unrelated_names_are_not_guessed() {
        let controls = [control("Bookmarks", 10, 10), control("Settings", 90, 10)];
        assert_eq!(find(&controls, "Send", None), Match::None);
        assert_eq!(find(&controls, "", None), Match::None);
    }

    #[test]
    fn an_enabled_control_beats_a_disabled_twin() {
        let mut off = control("Next", 10, 10);
        off.enabled = false;
        let controls = [off, control("Next", 300, 10)];
        assert_eq!(find(&controls, "Next", None), Match::One(1));
    }

    #[test]
    fn a_name_is_not_found_inside_a_word() {
        assert_eq!(likeness("desktop pinned", "top"), 0.0);
        assert!(likeness("go to the top", "top") > 0.0);
        assert!(likeness("설정", "고급 설정") > 0.0);
        assert!(likeness("저장", "다른이름으로저장") > 0.0);
        assert!(is_titled_prefix(
            "release notes 3 minutes 12 seconds",
            "release notes"
        ));
        assert!(!is_titled_prefix("ok button", "ok"));
    }
}
