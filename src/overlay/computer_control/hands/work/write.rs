//! Putting text into whatever has the focus.

use std::time::{Duration, Instant};

use super::{Run, Trouble, input, window_title};
use crate::overlay::computer_control::eyes::{FineLook, Focus, Patience, front, screen_fine_look};
use crate::overlay::computer_control::hands::keys::parse_key_sequence;
use crate::overlay::utils::clipboard::lend_clipboard;
use sgt_control_core::diary;
use sgt_control_core::steps::Step;
use sgt_control_core::types::Control;

const MOST_ECHO_CHARS: usize = 120;
const NOTHING_APPEARED: &str = "the text did not appear anywhere: the keyboard was not in a place that \
    takes text. Click into the place where it belongs, by x and y, and type again";
const MENU_IS_OPEN: &str = "nothing was typed: a menu or list is open, and there every letter chooses \
    an entry. Click the entry, or close the menu with esc first";
const PASSWORD: &str = "this is a password field; the user has to type it";
/// A program that is busy takes the text late. The clipboard must not be given
/// back before that.
const TAKES_AT_LEAST: Duration = Duration::from_millis(250);
const TAKES_AT_MOST: Duration = Duration::from_millis(1800);
const FOCUS_COMES_WITHIN: Duration = Duration::from_millis(900);
const LOOK_AGAIN: Duration = Duration::from_millis(60);
/// How much of the end of a text has to be found in the field.
const TELLING_CHARS: usize = 24;

impl Run<'_> {
    pub(super) fn type_into(
        &self,
        step: &Step,
        text: &str,
        replace: bool,
    ) -> Result<Option<String>, Trouble> {
        let target = &step.target;
        let destination = if target.is_given() {
            let resolved = self.locate_resolved(target)?;
            let spot = &resolved.spot;
            if spot.password {
                return Err(Trouble::Problem("password_field", PASSWORD.to_string()));
            }
            self.vet_before_click(step, &resolved)?;
            self.record_resolved(self.target_info(&resolved));
            self.go_to(spot)?;
            input::click(input::Button::Left, 1, self.reins())?;
            self.rest(Patience::STEP)?;
            Some(resolved.spot)
        } else {
            None
        };
        let owner = front();
        let focus = self.wait_for_a_field()?;
        if let Some(spot) = &destination
            && !focus.as_ref().is_some_and(|field| {
                let control = &field.control;
                match (&spot.mark, &control.mark) {
                    (Some(a), Some(b)) if control.kind == spot.kind => a == b,
                    _ => control.area.with_margin().contains(spot.area.center()),
                }
            })
        {
            return Err(Trouble::Problem(
                "stale_target",
                "The requested field did not receive focus. No text was sent.".into(),
            ));
        }
        if focus.as_ref().is_some_and(|focus| focus.control.password) {
            return Err(Trouble::Problem("password_field", PASSWORD.to_string()));
        }
        // A number field holds one value, so a new one takes the place of the
        // old, unless the step before typed the beginning of it.
        let replace = replace
            || focus
                .as_ref()
                .is_some_and(|focus| focus.control.kind == "number field" && !self.types_on);
        if replace {
            let field = focus
                .as_ref()
                .filter(|f| f.is_text_field() || f.control.editable)
                .ok_or_else(|| {
                    Trouble::Problem(
                        "not_editable",
                        "No editable field could be identified. No text was sent.".into(),
                    )
                })?;
            if owner.as_ref().is_none_or(|w| !w.is_in_front()) {
                return Err(focus_changed());
            }
            if exact_value(field) == Some(text) {
                return Ok(Some("The field already contains the exact value.".into()));
            }
            if has_text_to_select(field) {
                input::press_chords(&parse_key_sequence("ctrl+a")?, self.reins())?;
                self.reins().pause(LOOK_AGAIN)?;
                let selected = self.eyes.focused();
                if !same_field(field, selected.as_ref())
                    || owner.as_ref().is_none_or(|w| !w.is_in_front())
                {
                    return Err(focus_changed());
                }
                if selected
                    .as_ref()
                    .and_then(|f| f.text.as_ref())
                    .and_then(|t| t.is_all_selected)
                    == Some(false)
                {
                    return Err(Trouble::Problem(
                        "selection_failed",
                        "The field did not select its full value. No replacement was sent.".into(),
                    ));
                }
            }
        }
        let is_field = focus.as_ref().is_some_and(Focus::is_text_field);
        let is_risky = !is_field && would_be_shortcuts(text);
        if !((is_risky || input::is_better_pasted(text)) && self.paste(text)?) {
            if is_risky {
                return Err(Trouble::Problem(
                    "text_missing",
                    NOTHING_APPEARED.to_string(),
                ));
            }
            input::type_text(text, self.reins())?;
        }
        self.rest_after_keys()?;
        if let (Some(before), Some(window)) = (&focus, &owner)
            && (replace || check_insertion(before, text))
        {
            let started = Instant::now();
            loop {
                self.reins().check()?;
                let now = self.eyes.focused();
                if !window.is_in_front() || !same_field(before, now.as_ref()) {
                    return Err(focus_changed());
                }
                let actual = now.as_ref().and_then(exact_value);
                let verified = if replace {
                    actual == Some(text)
                } else {
                    exact_value(before)
                        .zip(actual)
                        .is_some_and(|(old, new)| inserted(old, new, text))
                };
                if verified {
                    sgt_control_core::trace_event!(
                        "event=text_effect verified=true replace={replace}"
                    );
                    let note = if replace {
                        "Verified the exact value in the same field."
                    } else {
                        "Verified the insertion in the same field."
                    };
                    return Ok(Some(note.into()));
                }
                if started.elapsed() >= FOCUS_COMES_WITHIN {
                    sgt_control_core::trace_event!(
                        "event=text_effect verified=false readable={}",
                        actual.is_some()
                    );
                    let detail = actual.map_or_else(
                        || "no complete value was available".into(),
                        |value| format!("the field reads {:?}", ending(value)),
                    );
                    return Err(Trouble::Problem(
                        if replace {
                            "replace_unverified"
                        } else {
                            "insert_unverified"
                        },
                        format!(
                            "Input was sent once but the requested value was not verified: {detail}. Inspect before further changes."
                        ),
                    ));
                }
                self.reins().pause(LOOK_AGAIN)?;
            }
        }
        if self.keys_go_on {
            return Ok(None);
        }
        Ok(self.eyes.focused().and_then(|focus| {
            let text = focus.text.filter(|text| !text.is_empty())?;
            let name = focus.control.name;
            Some(format!("{name:?} now reads {:?}", ending(text.latest())))
        }))
    }

    /// A click or a new dialog moves the focus a moment later.
    fn wait_for_a_field(&self) -> Result<Option<Focus>, Trouble> {
        let started = Instant::now();
        loop {
            let focus = self.eyes.focused();
            let is_field = focus.as_ref().is_some_and(Focus::is_text_field);
            if !is_field && self.eyes.open_list().is_some() {
                if started.elapsed() >= FOCUS_COMES_WITHIN {
                    return Err(Trouble::Problem("menu_open", MENU_IS_OPEN.to_string()));
                }
                self.reins().pause(LOOK_AGAIN)?;
                continue;
            }
            match focus {
                Some(focus) if !focus.takes_text() => {
                    if started.elapsed() >= FOCUS_COMES_WITHIN {
                        let control = focus.control;
                        return Err(Trouble::Problem(
                            "not_editable",
                            format!(
                                "nothing was typed: the keyboard is on the {} {:?} of {:?}, which \
                             takes no text. Get to a text field first",
                                control.kind,
                                control.name,
                                window_title()
                            ),
                        ));
                    }
                }
                focus => return Ok(focus),
            }
            self.reins().pause(LOOK_AGAIN)?;
        }
    }

    /// Returns whether the text is there; without the clipboard it is typed.
    fn paste(&self, text: &str) -> Result<bool, Trouble> {
        self.reins().check()?;
        let before = screen_fine_look(self.screen)?;
        let kept = match lend_clipboard(text) {
            Ok(kept) => kept,
            Err(error) => {
                crate::log_info!("[Control] typing instead of pasting: {error:#}");
                return Ok(false);
            }
        };
        let done = input::press_chords(&parse_key_sequence("ctrl+v")?, self.reins())
            .and_then(|()| self.wait_until_taken(text, &before));
        if let Err(error) = kept.give_back() {
            crate::log_info!("[Control] the clipboard was not given back: {error:#}");
        }
        done.map(|()| true)
    }

    fn wait_until_taken(&self, text: &str, before: &FineLook) -> Result<(), Trouble> {
        let started = Instant::now();
        loop {
            self.reins().pause(LOOK_AGAIN)?;
            let focused = self.eyes.focused();
            let is_page = focused
                .as_ref()
                .is_some_and(|focus| focus.control.kind == "page");
            let field = focused.and_then(|focus| focus.text);
            let there = match field.as_ref() {
                Some(field) if field.before_cursor.is_some() => ends_up_in(text, field.latest()),
                Some(field) if !is_page => {
                    ends_up_in(text, field.latest())
                        || screen_fine_look(self.screen)?.shows_more_than(before)
                }
                _ => screen_fine_look(self.screen)?.shows_more_than(before),
            };
            let waited = started.elapsed();
            if (there && waited >= TAKES_AT_LEAST) || waited >= TAKES_AT_MOST {
                diary::note("  pasted", || format!("seen {there} after {waited:.0?}"));
                return match there {
                    true => Ok(()),
                    false => Err(Trouble::Problem(
                        "text_missing",
                        NOTHING_APPEARED.to_string(),
                    )),
                };
            }
        }
    }
}

/// Typing into a cell of a table replaces it anyway. There, and where nothing
/// is written yet, "select all" would take hold of everything around.
fn has_text_to_select(focus: &Focus) -> bool {
    focus.control.kind != "row"
        && focus
            .text
            .as_ref()
            .is_none_or(|text| !text.start.is_empty() && text.is_all_selected != Some(true))
}

fn ends_up_in(text: &str, value: &str) -> bool {
    let letters = |text: &str| -> String { text.chars().filter(|c| c.is_alphanumeric()).collect() };
    let text = letters(text);
    let from = text.chars().count().saturating_sub(TELLING_CHARS);
    let end: String = text.chars().skip(from).collect();
    letters(value).contains(&end)
}

fn check_insertion(field: &Focus, text: &str) -> bool {
    matches!(field.control.kind.as_str(), "text field" | "number field")
        && !text.contains(['\r', '\n'])
        && field
            .text
            .as_ref()
            .is_some_and(|value| value.can_check_insertion(text))
}

/// The inserted text must explain the change at a single caret or selection.
/// Finding that text somewhere in a pre-existing value proves nothing.
fn inserted(old: &str, new: &str, text: &str) -> bool {
    !text.is_empty()
        && old != new
        && new.char_indices().any(|(at, _)| {
            let (prefix, rest) = new.split_at(at);
            rest.strip_prefix(text).is_some_and(|suffix| {
                old.strip_prefix(prefix)
                    .is_some_and(|tail| tail.ends_with(suffix))
            })
        })
}

fn focus_changed() -> Trouble {
    Trouble::Problem(
        "focus_changed",
        "The focused field changed. Check the value before further input.".into(),
    )
}

fn exact_value(field: &Focus) -> Option<&str> {
    field.text.as_ref()?.complete()
}

fn same_field(before: &Focus, after: Option<&Focus>) -> bool {
    after.is_some_and(|f| same_control(&before.control, &f.control))
}

fn same_control(before: &Control, after: &Control) -> bool {
    !after.password
        && before.kind == after.kind
        && match (&before.mark, &after.mark) {
            (Some(a), Some(b)) => a == b,
            (None, None) => {
                !before.area.is_empty() && before.area == after.area && before.owner == after.owner
            }
            _ => false,
        }
}

/// The last part of a field, which is where new text appears.
fn ending(value: &str) -> String {
    let count = value.chars().count();
    if count <= MOST_ECHO_CHARS {
        return value.to_string();
    }
    let tail: String = value.chars().skip(count - MOST_ECHO_CHARS).collect();
    format!("…{tail}")
}

/// Where no field takes them, letters are shortcuts, one after the other.
/// Pasting is a single key, and shows whether anything takes the text.
fn would_be_shortcuts(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_may_be_shortcuts_but_numbers_are_not() {
        assert!(would_be_shortcuts("C:\\film.mp4"));
        assert!(!would_be_shortcuts("-2.5"));
    }

    #[test]
    fn a_text_is_recognized_in_what_an_editor_made_of_it() {
        let text = "Shopping\n- milk\n- 2 lemons";
        assert!(ends_up_in(
            text,
            "notes\r\rShopping\r\u{2022} milk\r\u{2022} 2 lemons\r"
        ));
        assert!(!ends_up_in(text, "Shopping\r- milk"));
    }

    #[test]
    fn insertion_requires_a_change_explained_by_the_supplied_text() {
        assert!(inserted("abc", "aβbc", "β"));
        assert!(inserted("abc", "aβc", "β"));
        assert!(inserted("aa", "aaa", "a"));
        assert!(!inserted("abc", "abc", "b"));
        assert!(!inserted("abc", "xbc", "b"));
        assert!(!inserted("a", "ab", "bc"));
    }

    #[test]
    fn same_geometry_does_not_override_a_different_field_identity() {
        let before = Control {
            mark: Some("a".into()),
            ..Control::default()
        };
        let mut now = before.clone();
        assert!(same_control(&before, &now));
        now.mark = Some("b".into());
        assert!(!same_control(&before, &now));
        now.mark.clone_from(&before.mark);
        now.password = true;
        assert!(!same_control(&before, &now));
    }

    #[test]
    fn only_the_end_of_a_long_field_is_reported() {
        assert_eq!(ending("short"), "short");
        assert!(ending(&"a".repeat(500)).chars().count() == MOST_ECHO_CHARS + 1);
    }
}
