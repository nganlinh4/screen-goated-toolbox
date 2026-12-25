//! The whole text of the page or document in front, in view or not.
//!
//! Who decides without it has to scroll and look to read, one picture at a time.

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::*;
use windows::core::BSTR;

use super::text::{clean_text, filter_by_query, truncate_chars};
use super::{Eyes, primary_document, win};
use crate::overlay::computer_control::eyes::Area;
use crate::overlay::computer_control::trace;

/// With 60,000 characters of English a decision took no longer and was as good.
/// Other scripts need up to three times the tokens.
const MOST_CHARS: usize = 40_000;
/// A program that needs longer is busy with something else.
const WITHIN: Duration = Duration::from_millis(1_500);
const STILL_WANTED_CHECK: Duration = Duration::from_millis(30);
const LONGEST_DOCUMENT: i32 = 400_000;

/// A stretch of a text and where it stands in the whole.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct PageText {
    text: String,
    from: usize,
    total: usize,
}

impl PageText {
    pub(super) fn cut(all: &str, from: usize, most: usize) -> Self {
        Self {
            text: all.chars().skip(from).take(most).collect(),
            from,
            total: all.chars().count(),
        }
    }

    pub(in crate::overlay::computer_control) fn as_str(&self) -> &str {
        &self.text
    }

    /// The lines around these words, or the beginning when they are nowhere.
    pub(in crate::overlay::computer_control) fn about(
        &self,
        words: Option<&str>,
        most: usize,
    ) -> String {
        let lines = words.map(|words| filter_by_query(&self.text, words));
        let lines = lines.filter(|lines| !lines.is_empty());
        truncate_chars(lines.as_deref().unwrap_or(&self.text), most).0
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// For a model: the first `most` characters of it, and how to get the rest.
    pub(in crate::overlay::computer_control) fn told(&self, most: usize) -> String {
        let text: String = self.text.chars().take(most).collect();
        let end = self.from + text.chars().count();
        let rest = match end < self.total {
            true => format!(
                "\nThe text goes on. read with from={end} gives the next part, read with query \
                 searches all of it."
            ),
            false => String::new(),
        };
        format!(
            "characters {} to {end} of {}:\n\"\"\"\n{text}\n\"\"\"{rest}",
            self.from, self.total
        )
    }
}

/// Read on a thread of its own, because a busy program can keep it waiting.
pub(in crate::overlay::computer_control) fn text_in_front(
    is_wanted: impl Fn() -> bool,
) -> Option<PageText> {
    let started = Instant::now();
    let (sender, read) = channel();
    trace::spawn(move || {
        let _ = sender.send(Eyes::new().ok().and_then(|eyes| eyes.page_text()));
    });
    let text = loop {
        match read.recv_timeout(STILL_WANTED_CHECK) {
            Ok(text) => break text,
            Err(RecvTimeoutError::Timeout) if is_wanted() && started.elapsed() < WITHIN => {}
            Err(_) => break None,
        }
    };
    trace::event!(
        "event=page_text chars={} duration_ms={}",
        text.as_ref().map_or(0, |text| text.total),
        started.elapsed().as_millis()
    );
    text
}

/// Words of the document that were asked into view.
pub(in crate::overlay::computer_control) struct Revealed(IUIAutomationTextRange);

impl Revealed {
    /// Where the element with these words is now.
    pub(in crate::overlay::computer_control) fn area(&self) -> Option<Area> {
        let element = unsafe { self.0.GetEnclosingElement() }.ok()?;
        let area = Area::from_rect(unsafe { element.CurrentBoundingRectangle() }.ok()?);
        (!area.is_empty()).then_some(area)
    }
}

impl Eyes {
    pub(in crate::overlay::computer_control) fn page_text(&self) -> Option<PageText> {
        #[cfg(test)]
        crate::overlay::computer_control::hands::fence::check_sight().ok()?;
        let text = PageText::cut(&all_text(&self.pattern_in_front()?)?, 0, MOST_CHARS);
        (!text.is_empty()).then_some(text)
    }

    /// All that the document of a window says, or nothing without a document.
    pub(in crate::overlay::computer_control::eyes) fn document_text(
        &self,
        window: HWND,
    ) -> Option<String> {
        let document = primary_document(&self.reader.automation, window)?;
        let pattern = unsafe { document.element.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
        all_text(&pattern)
    }

    fn pattern_in_front(&self) -> Option<IUIAutomationTextPattern> {
        let windows = win::front_group();
        let mut documents = windows
            .iter()
            .filter_map(|window| primary_document(&self.reader.automation, window.handle()));
        unsafe {
            documents
                .next()?
                .element
                .GetCurrentPatternAs(UIA_TextPatternId)
        }
        .ok()
    }

    /// Scroll the document in front to where these words stand first.
    pub(in crate::overlay::computer_control) fn reveal(
        &self,
        words: &str,
    ) -> Result<Revealed, &'static str> {
        let pattern = self
            .pattern_in_front()
            .ok_or("no page or document in front offers its text; scroll instead")?;
        unsafe {
            let range = pattern
                .DocumentRange()
                .and_then(|all| all.FindText(&BSTR::from(words), false, true))
                .map_err(|_| {
                    "these words are not in the text of the page; give a part of one line, exactly \
                     as it is written there"
                })?;
            range
                .ScrollIntoView(true)
                .map_err(|_| "the program does not bring its text into view; scroll instead")?;
            Ok(Revealed(range))
        }
    }
}

pub(super) fn all_text(pattern: &IUIAutomationTextPattern) -> Option<String> {
    let raw = unsafe { pattern.DocumentRange().ok()?.GetText(LONGEST_DOCUMENT) }.ok()?;
    Some(clean_text(&raw.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_says_where_it_stands_and_how_it_goes_on() {
        let part = PageText::cut("abcdefgh", 2, 4);
        assert_eq!(
            part.told(100),
            "characters 2 to 6 of 8:\n\"\"\"\ncdef\n\"\"\"\nThe text goes on. read with from=6 \
             gives the next part, read with query searches all of it."
        );
        assert!(part.told(1).contains("characters 2 to 3 of 8"));
        let all = PageText::cut("한글", 0, 4).told(100);
        assert_eq!(all, "characters 0 to 2 of 2:\n\"\"\"\n한글\n\"\"\"");
        assert!(PageText::cut("abc", 3, 4).is_empty());
    }

    #[test]
    fn a_look_for_words_never_comes_back_empty() {
        let page = PageText::cut("One\nTwo\nThree\nFour\nFive", 0, 100);
        assert_eq!(page.about(Some("four"), 100), "Three\nFour\nFive");
        assert_eq!(page.about(Some("six"), 7), "One\nTwo…");
        assert_eq!(page.about(None, 3), "One…");
    }

    #[test]
    fn nobody_waits_for_a_text_that_is_not_wanted_any_more() {
        let started = Instant::now();
        text_in_front(|| false);
        assert!(started.elapsed() < WITHIN);
    }
}
