//! Words that are only drawn: plain to see, but not among what the program in
//! front reports about itself. A number between two buttons, the labels of a
//! chart and the messages of a game are like that. Text recognition misses many
//! single digits, so this shows where to look, not all there is.

use std::time::Instant;

use super::capture::{Area, Screen};
use super::matching::plain;
use super::names::Control;
use super::{Eyes, windows, written};
use crate::overlay::computer_control::trace;

/// With fewer reported words than this for each one that can be read, the
/// program keeps its text in one piece, which has to be asked for.
const LABELS_PER_WORD: usize = 4;
/// Recognition gets some words of a long line wrong.
const SAID_SHARE: f64 = 0.6;

/// Everything that is written in the window in front and that no text element
/// of it covers. Made for a thread of its own.
pub(super) fn words(screen: Screen) -> Vec<Control> {
    let started = Instant::now();
    let found = read(screen).unwrap_or_else(|error| {
        crate::log_info!("[Control] could not compare picture and names: {error:#}");
        Vec::new()
    });
    trace::event!(
        "event=drawn_words count={} duration_ms={}",
        found.len(),
        started.elapsed().as_millis()
    );
    found
}

fn read(screen: Screen) -> anyhow::Result<Vec<Control>> {
    let group = windows::front_group();
    let size = |area: Area| i64::from(area.width) * i64::from(area.height);
    let Some(main) = group.iter().max_by_key(|window| size(window.area)) else {
        return Ok(Vec::new());
    };
    let area = main.area.clipped_to(screen.area);
    if area.is_empty() {
        return Ok(Vec::new());
    }
    let mut labels = written::labels_in(area)?;
    labels.retain(|label| is_a_word(&label.name));
    let eyes = Eyes::new()?;
    let reported: Vec<Area> = group
        .iter()
        .flat_map(|window| eyes.reader.text_places(window.handle()).unwrap_or_default())
        .collect();
    let open = windows::open();
    labels.retain(|label| {
        let center = label.area.center();
        let is_in_front = open
            .iter()
            .find(|window| !window.minimized && window.area.contains(center))
            .is_some_and(|top| group.iter().any(|window| window.is_same(top)));
        is_in_front && !reported.iter().any(|place| place.contains(center))
    });
    if labels.len() > reported.len() * LABELS_PER_WORD
        && let Some(text) = eyes.page_text()
    {
        let text = plain(text.as_str());
        labels.retain(|label| !says(&text, &plain(&label.name)));
    }
    Ok(labels)
}

/// Those that no control explains either. An entry or an area names itself, not
/// what is drawn inside it.
pub(super) fn unexplained(mut labels: Vec<Control>, controls: &[Control]) -> Vec<Control> {
    labels.retain(|label| {
        !controls.iter().any(|control| {
            control.area.contains(label.area.center())
                && (!holds_others(control.kind) || says(&plain(&control.name), &plain(&label.name)))
        })
    });
    labels
}

fn holds_others(kind: &str) -> bool {
    matches!(
        kind,
        "" | "page" | "list item" | "row" | "tree item" | "item"
    )
}

/// Whether most of the words of `label` stand in `text`. Both are [`plain`].
fn says(text: &str, label: &str) -> bool {
    if text.contains(label) {
        return true;
    }
    let words: Vec<&str> = label.split(' ').collect();
    let known = words.iter().filter(|word| text.contains(**word)).count();
    words.len() > 1 && known as f64 >= words.len() as f64 * SAID_SHARE
}

/// Icons are often read as a single letter.
fn is_a_word(name: &str) -> bool {
    let is_telling = |c: char| c.is_ascii_digit() || (!c.is_ascii() && c.is_alphanumeric());
    name.chars().any(is_telling) || name.chars().filter(char::is_ascii_alphabetic).count() > 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str, kind: &'static str, [left, top, width, height]: [i32; 4]) -> Control {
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
            ..Control::default()
        }
    }

    #[test]
    fn what_a_program_does_not_report_stays_in_view() {
        let controls = [
            at("Entry about lamps", "row", [0, 0, 500, 100]),
            at("Up", "button", [10, 60, 20, 20]),
            at("Everything", "page", [0, 0, 1000, 1000]),
        ];
        let labels = vec![
            at("-7", written::KIND, [40, 60, 20, 20]),
            at("Up", written::KIND, [12, 62, 16, 16]),
            at("about lamps", written::KIND, [40, 10, 90, 20]),
            at("The price has changed", written::KIND, [600, 400, 200, 20]),
        ];
        let left: Vec<String> = unexplained(labels, &controls)
            .into_iter()
            .map(|label| label.name)
            .collect();
        assert_eq!(left, ["-7", "The price has changed"]);
    }

    #[test]
    fn a_line_with_a_misread_word_is_still_known() {
        let text = plain("Rice sticks when the pan is too cold.");
        assert!(says(&text, &plain("Rice sticks whon the pan")));
        assert!(!says(&text, &plain("Rice prices rise again")));
        assert!(!says(&text, "7"));
    }

    #[test]
    fn a_lone_letter_is_taken_for_an_icon() {
        assert!(is_a_word("7") && is_a_word("OK") && is_a_word("가"));
        assert!(!is_a_word("O") && !is_a_word("^") && !is_a_word("v >"));
    }
}
