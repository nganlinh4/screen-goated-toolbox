//! The text of a document that offers it as a whole, preserving the boundary
//! between viewport-visible text and off-screen loaded document text.

use std::time::{Duration, Instant};

use sgt_control_core::eyes_shared::clean_text;
use sgt_control_core::types::PageText;
use windows::Win32::UI::Accessibility::*;
use windows::core::BSTR;

use super::whole::visible_ranges;

const MAX_DOC_SCAN_CHARS: i32 = 24_000;
/// Looking for words in a document of any length.
const MOST_PASSAGES: usize = 24;
const LONGEST_SEARCH: Duration = Duration::from_millis(1500);
/// A paragraph longer than this is shown only around the words.
const LONGEST_PASSAGE: i32 = 1_200;
const CHARS_AROUND: i32 = 300;

/// How much of the text a reading had before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Covers {
    Everything,
    Beginning,
    Visible,
}

impl Covers {
    /// What the reader has to know before calling something absent.
    pub(super) fn limit(self) -> Option<&'static str> {
        match self {
            Self::Everything => None,
            Self::Beginning => {
                Some("the text is longer than what was read; what is not here may still be in it")
            }
            Self::Visible => {
                Some("only what is on the screen now was read; there may be more to scroll to")
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Reading {
    pub text: String,
    pub source: &'static str,
    pub covers: Covers,
    /// Already only the passages that were asked for.
    pub is_excerpt: bool,
}

impl Reading {
    pub(super) fn visible(text: String, source: &'static str) -> Self {
        Self {
            text,
            source,
            covers: Covers::Visible,
            is_excerpt: false,
        }
    }

    fn whole(text: String, is_cut: bool) -> Self {
        Self {
            text,
            source: "document",
            covers: match is_cut {
                true => Covers::Beginning,
                false => Covers::Everything,
            },
            is_excerpt: false,
        }
    }
}

pub(super) fn read(document: &IUIAutomationElement, query: Option<&str>) -> Option<Reading> {
    let pattern: IUIAutomationTextPattern =
        unsafe { document.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
    let visible = unsafe { visible_ranges(&pattern, MAX_DOC_SCAN_CHARS as usize) };
    let full = unsafe {
        pattern
            .DocumentRange()
            .and_then(|all| all.GetText(MAX_DOC_SCAN_CHARS))
    };
    let (full, is_cut) = full.map_or_else(
        |_| (String::new(), false),
        |raw| {
            (
                clean_text(&raw.to_string()),
                raw.len() >= MAX_DOC_SCAN_CHARS as usize,
            )
        },
    );
    if is_cut
        && let Some(query) = query
        && let Some(passages) = unsafe { passages(&pattern, query) }
    {
        return Some(passages);
    }
    combine(visible, full, is_cut)
}

/// Never discard the visible/off-screen boundary when visible ranges appear inside `full`.
fn combine(visible: Vec<String>, full: String, is_cut: bool) -> Option<Reading> {
    if visible.is_empty() && full.is_empty() {
        return None;
    }
    if full.is_empty() {
        return Some(Reading::visible(visible.join("\n"), "document_visible"));
    }
    if visible.is_empty() {
        let page = PageText::cut(&full, 0, MAX_DOC_SCAN_CHARS as usize);
        return Some(Reading::whole(
            page.told(MAX_DOC_SCAN_CHARS as usize),
            is_cut,
        ));
    }
    let total = full.chars().count();
    let page = PageText::from_visible_ranges_and_full(visible, full, total, is_cut);
    if page.has_offscreen() {
        Some(Reading::whole(
            page.told(MAX_DOC_SCAN_CHARS as usize),
            is_cut,
        ))
    } else {
        Some(Reading::whole(page.full, is_cut))
    }
}

/// Every place in the whole document where the words stand, however long it is.
/// `None` when the program finds none, or cannot search.
unsafe fn passages(pattern: &IUIAutomationTextPattern, query: &str) -> Option<Reading> {
    let started = Instant::now();
    let words = BSTR::from(query);
    let mut found: Vec<String> = Vec::new();
    unsafe {
        let rest = pattern.DocumentRange().ok()?;
        let is_complete = loop {
            let Ok(hit) = rest.FindText(&words, false, true) else {
                break true;
            };
            if found.len() >= MOST_PASSAGES || started.elapsed() >= LONGEST_SEARCH {
                break false;
            }
            let Some((text, passage)) = passage_around(&hit) else {
                break false;
            };
            if found.last() != Some(&text) {
                found.push(text);
            }
            if rest
                .MoveEndpointByRange(
                    TextPatternRangeEndpoint_Start,
                    &passage,
                    TextPatternRangeEndpoint_End,
                )
                .is_err()
            {
                break false;
            }
        };
        (!found.is_empty()).then(|| Reading {
            is_excerpt: true,
            ..Reading::whole(found.join("\n...\n"), !is_complete)
        })
    }
}

/// The paragraph around a hit and where it ends, or the nearest words when that
/// would be the whole page.
unsafe fn passage_around(hit: &IUIAutomationTextRange) -> Option<(String, IUIAutomationTextRange)> {
    unsafe {
        let paragraph = hit.Clone().ok()?;
        if paragraph.ExpandToEnclosingUnit(TextUnit_Paragraph).is_ok() {
            let raw = paragraph.GetText(LONGEST_PASSAGE).ok()?;
            let text = clean_text(&raw.to_string());
            if raw.len() < LONGEST_PASSAGE as usize && !text.is_empty() {
                return Some((text, paragraph));
            }
        }
        let around = hit.Clone().ok()?;
        for (end, count) in [
            (TextPatternRangeEndpoint_Start, -CHARS_AROUND),
            (TextPatternRangeEndpoint_End, CHARS_AROUND),
        ] {
            around
                .MoveEndpointByUnit(end, TextUnit_Character, count)
                .ok()?;
        }
        let text = clean_text(&around.GetText(LONGEST_PASSAGE).ok()?.to_string());
        Some((text, around))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_was_not_read_to_its_end_says_so() {
        let reading = combine(Vec::new(), "Start of a long text".to_string(), true).unwrap();
        assert_eq!(reading.covers, Covers::Beginning);
        assert!(reading.covers.limit().is_some());
        assert!(!reading.text.contains("NOT currently visible"));
        let reading = combine(Vec::new(), "All of it".to_string(), false).unwrap();
        assert_eq!(reading.covers.limit(), None);
        assert!(combine(Vec::new(), String::new(), false).is_none());
    }

    #[test]
    fn keeps_visible_and_offscreen_separate_even_when_visible_is_at_start_of_full() {
        let reading = combine(
            vec!["Here".to_string()],
            "Here\nand more below".to_string(),
            false,
        )
        .unwrap();
        assert!(reading.text.contains("[Visible on screen now]"));
        assert!(
            reading
                .text
                .contains("[Off-screen — NOT currently visible on screen]")
        );
        let off_pos = reading
            .text
            .find("[Off-screen — NOT currently visible on screen]")
            .unwrap();
        assert!(reading.text[..off_pos].contains("Here"));
        assert!(!reading.text[..off_pos].contains("and more below"));
        assert!(reading.text[off_pos..].contains("and more below"));

        let same = combine(vec!["All".to_string()], "All".to_string(), false).unwrap();
        assert_eq!(same.text, "All");

        let vis_only = combine(vec!["Here".to_string()], String::new(), false).unwrap();
        assert_eq!(vis_only.covers, Covers::Visible);
    }
}
