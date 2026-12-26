//! Putting text into whatever has the focus.

use std::time::{Duration, Instant};

use super::{Run, Trouble, input, window_title};
use crate::overlay::computer_control::eyes::{FineLook, Focus, Patience, screen_fine_look};
use crate::overlay::computer_control::hands::keys::parse_key_sequence;
use crate::overlay::utils::clipboard::lend_clipboard;
use sgt_control_core::diary;
use sgt_control_core::steps::Step;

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
        if target.is_given() {
            let resolved = self.locate_resolved(target)?;
            let spot = &resolved.spot;
            if spot.password {
                return Err(Trouble::Problem("password_field", PASSWORD.to_string()));
            }
            self.record_resolved(self.target_info(&resolved));
            self.go_to(spot)?;
            input::click(input::Button::Left, 1, self.reins())?;
            self.rest(Patience::STEP)?;
        }
        let focus = self.wait_for_a_field()?;
        if focus.as_ref().is_some_and(|focus| focus.control.password) {
            return Err(Trouble::Problem("password_field", PASSWORD.to_string()));
        }
        // A number field holds one value, so a new one takes the place of the
        // old, unless the step before typed the beginning of it.
        let replace = replace
            || focus
                .as_ref()
                .is_some_and(|focus| focus.control.kind == "number field" && !self.types_on);
        if replace && focus.as_ref().is_none_or(has_text_to_select) {
            input::press_chords(&parse_key_sequence("ctrl+a")?, self.reins())?;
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
        if replace {
            self.make_sure_it_is_replaced(text)?;
        }
        self.rest_after_keys()?;
        if self.keys_go_on {
            return Ok(None);
        }
        Ok(self.eyes.focused().and_then(|focus| {
            let text = focus.text.filter(|text| !text.is_empty())?;
            let name = focus.control.name;
            Some(format!("{name:?} now reads {:?}", ending(text.latest())))
        }))
    }

    /// Some fields do not know ctrl+a, so the new text ends up behind the old.
    fn make_sure_it_is_replaced(&self, text: &str) -> Result<(), Trouble> {
        if self.left_in_front_of(text)?.is_none() {
            return Ok(());
        }
        input::press_chords(&parse_key_sequence("end,shift+home")?, self.reins())?;
        input::type_text(text, self.reins())?;
        match self.left_in_front_of(text)? {
            None => Ok(()),
            Some(whole) => Err(Trouble::Problem(
                "replace_failed",
                format!(
                    "the old text did not go away; the field now reads {:?}. Clear it first",
                    ending(&whole)
                ),
            )),
        }
    }

    /// What the field reads when there is still something before `text`.
    fn left_in_front_of(&self, text: &str) -> Result<Option<String>, Trouble> {
        self.reins().pause(LOOK_AGAIN)?;
        let field = self.eyes.focused().and_then(|focus| focus.text);
        Ok(field
            .map(|field| field.start)
            .filter(|whole| has_more_in_front(whole, text)))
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
    focus.control.kind != "row" && focus.text.as_ref().is_none_or(|text| !text.is_empty())
}

fn ends_up_in(text: &str, value: &str) -> bool {
    let letters = |text: &str| -> String { text.chars().filter(|c| c.is_alphanumeric()).collect() };
    let text = letters(text);
    let from = text.chars().count().saturating_sub(TELLING_CHARS);
    let end: String = text.chars().skip(from).collect();
    letters(value).contains(&end)
}

fn has_more_in_front(whole: &str, text: &str) -> bool {
    let (whole, text) = (whole.trim_end(), text.trim_end());
    !text.is_empty() && !whole.contains(['\r', '\n']) && whole != text && whole.ends_with(text)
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
    fn old_text_before_the_new_one_is_noticed() {
        assert!(has_more_in_front("old=A1:B6", "=A1:B6"));
        assert!(!has_more_in_front("=A1:B6", "=A1:B6"));
        // Completed by the program, which is what the user would see too.
        assert!(!has_more_in_front("example.com/start", "example.com"));
        assert!(!has_more_in_front("first line\rlast", "last"));
    }

    #[test]
    fn only_the_end_of_a_long_field_is_reported() {
        assert_eq!(ending("short"), "short");
        assert!(ending(&"a".repeat(500)).chars().count() == MOST_ECHO_CHARS + 1);
    }
}
