//! The text of a document that offers it as a whole, and an honest word about
//! how much of it was read.

use std::time::{Duration, Instant};

use windows::Win32::UI::Accessibility::*;
use windows::core::BSTR;

use super::MAX_TEXT_CHARS;
use super::text::clean_text;

const MAX_DOC_SCAN_CHARS: i32 = 24_000;
const MAX_VISIBLE_RANGES: i32 = 64;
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
    let visible = unsafe { visible_ranges_text(&pattern) }.map(|raw| clean_text(&raw));
    let visible = visible.filter(|text| !text.is_empty());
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

/// What is on the screen comes first when it lies far down in the document.
fn combine(visible: Option<String>, full: String, is_cut: bool) -> Option<Reading> {
    match visible {
        Some(visible) if full.is_empty() => Some(Reading::visible(visible, "document_visible")),
        None if full.is_empty() => None,
        Some(visible) if full.find(&visible).is_none_or(|at| at > MAX_TEXT_CHARS / 2) => {
            Some(Reading::whole(format!("{visible}\n---\n{full}"), is_cut))
        }
        _ => Some(Reading::whole(full, is_cut)),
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

unsafe fn visible_ranges_text(pattern: &IUIAutomationTextPattern) -> Option<String> {
    unsafe {
        let ranges = pattern.GetVisibleRanges().ok()?;
        let count = ranges.Length().ok()?.min(MAX_VISIBLE_RANGES);
        let mut combined = String::new();
        for index in 0..count {
            let Ok(range) = ranges.GetElement(index) else {
                continue;
            };
            let remaining = (MAX_DOC_SCAN_CHARS as usize).saturating_sub(combined.len());
            if remaining == 0 {
                break;
            }
            if let Ok(chunk) = range.GetText(remaining as i32) {
                let text = chunk.to_string();
                if !text.trim().is_empty() {
                    if !combined.is_empty() {
                        combined.push('\n');
                    }
                    combined.push_str(&text);
                }
            }
        }
        (!combined.is_empty()).then_some(combined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_was_not_read_to_its_end_says_so() {
        let reading = combine(None, "Start of a long text".to_string(), true).unwrap();
        assert_eq!(reading.covers, Covers::Beginning);
        assert!(reading.covers.limit().is_some());
        let reading = combine(None, "All of it".to_string(), false).unwrap();
        assert_eq!(reading.covers.limit(), None);
        assert!(combine(None, String::new(), false).is_none());
    }

    #[test]
    fn what_is_on_the_screen_leads_when_it_is_far_down() {
        let far = format!("{}\nHere", "Line\n".repeat(MAX_TEXT_CHARS));
        let reading = combine(Some("Here".to_string()), far, false).unwrap();
        assert!(reading.text.starts_with("Here\n---\n"));
        let reading = combine(
            Some("Here".to_string()),
            "Here\nand more".to_string(),
            false,
        );
        assert_eq!(reading.unwrap().text, "Here\nand more");
        let reading = combine(Some("Here".to_string()), String::new(), false).unwrap();
        assert_eq!(reading.covers, Covers::Visible);
    }
}
