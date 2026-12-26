//! Foreground page/document text preserving the visible viewport vs off-screen boundary.

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use sgt_control_core::eyes_shared::clean_text;
use sgt_control_core::trace;
use sgt_control_core::types::{Area, PageText};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::*;
use windows::core::BSTR;

use super::super::capture::area_from_rect;
use super::{Eyes, primary_document, text_from_tree, win};

/// With 60,000 characters of English a decision took no longer and was as good.
/// Other scripts need up to three times the tokens.
const MOST_CHARS: usize = 40_000;
/// A program that needs longer is busy with something else.
const WITHIN: Duration = Duration::from_millis(1_500);
const STILL_WANTED_CHECK: Duration = Duration::from_millis(30);
const LONGEST_DOCUMENT: i32 = 400_000;
const SPARSE_VISIBLE_CHARS: usize = 40;

/// Read on a thread of its own because a busy program can keep UIA waiting.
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
    sgt_control_core::trace_event!(
        "event=page_text chars={} visible_chars={} offscreen={} duration_ms={}",
        text.as_ref().map_or(0, |t| t.total),
        text.as_ref().map_or(0, |t| t.visible.chars().count()),
        text.as_ref().is_some_and(PageText::has_offscreen),
        started.elapsed().as_millis()
    );
    text
}

/// Words of the document that were scrolled into view.
pub(in crate::overlay::computer_control) struct Revealed(IUIAutomationTextRange);

impl Revealed {
    /// Where the element with these words is now.
    pub(in crate::overlay::computer_control) fn area(&self) -> Option<Area> {
        let element = unsafe { self.0.GetEnclosingElement() }.ok()?;
        let area = area_from_rect(unsafe { element.CurrentBoundingRectangle() }.ok()?);
        (!area.is_empty()).then_some(area)
    }
}

impl Eyes {
    /// Extract BOTH viewport-visible text (`GetVisibleRanges`, falling back to
    /// visible-bounded UIA controls / OCR when sparse) AND full loaded document
    /// text (`DocumentRange().GetText(...)`, capped to `MOST_CHARS`).
    pub(in crate::overlay::computer_control) fn page_text(&self) -> Option<PageText> {
        #[cfg(test)]
        crate::overlay::computer_control::hands::fence::check_sight().ok()?;
        let (window, pattern) = self.doc_and_pattern_in_front()?;
        let raw_ranges = unsafe { visible_ranges(&pattern, LONGEST_DOCUMENT as usize) };
        let range_chars: usize = raw_ranges.iter().map(|s| s.chars().count()).sum();
        let vis_ranges = if range_chars >= SPARSE_VISIBLE_CHARS {
            raw_ranges
        } else {
            let from_tree = text_from_tree(&self.reader, window);
            let tree_chars = from_tree.chars().count();
            if tree_chars > range_chars {
                non_empty_lines(&from_tree)
            } else if !raw_ranges.is_empty() {
                raw_ranges
            } else {
                let mut labels = self.written();
                labels.sort_by_key(|spot| (spot.area.top / 16, spot.area.left));
                let lines: Vec<String> = labels.into_iter().map(|spot| spot.name).collect();
                non_empty_lines(&clean_text(&lines.join("\n")))
            }
        };
        let (full_raw, total, truncated) =
            full_text_bounded(&pattern, MOST_CHARS).unwrap_or_else(|| (String::new(), 0, false));
        let page = assemble_page_text(vis_ranges, full_raw, total, truncated);
        (!page.is_empty()).then_some(page)
    }

    /// All that the document of a window says, or nothing without a document.
    pub(in crate::overlay::computer_control::eyes) fn document_text(
        &self,
        window: HWND,
    ) -> Option<String> {
        let document = primary_document(&self.reader, window)?;
        let pattern = unsafe { document.element.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
        all_text(&pattern)
    }

    fn doc_and_pattern_in_front(&self) -> Option<(HWND, IUIAutomationTextPattern)> {
        let windows = win::front_group();
        for window in windows {
            if let Some(doc) = primary_document(&self.reader, window.handle())
                && let Ok(pattern) = unsafe { doc.element.GetCurrentPatternAs(UIA_TextPatternId) }
            {
                return Some((window.handle(), pattern));
            }
        }
        None
    }

    /// Scroll the document in front to where these words stand first.
    pub(in crate::overlay::computer_control) fn reveal(
        &self,
        words: &str,
    ) -> Result<Revealed, &'static str> {
        let (_, pattern) = self
            .doc_and_pattern_in_front()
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

pub(super) fn assemble_page_text(
    visible_ranges: Vec<String>,
    full: String,
    total: usize,
    truncated: bool,
) -> PageText {
    if visible_ranges.is_empty() && full.is_empty() {
        return PageText::default();
    }
    if full.is_empty() {
        return PageText::from_visible_only(visible_ranges.join("\n"));
    }
    if visible_ranges.is_empty() {
        let mut page = PageText::cut(&full, 0, MOST_CHARS);
        page.total = page.total.max(total);
        page.truncated |= truncated;
        return page;
    }
    PageText::from_visible_ranges_and_full(visible_ranges, full, total, truncated)
}

fn non_empty_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

pub(super) fn all_text(pattern: &IUIAutomationTextPattern) -> Option<String> {
    let raw = unsafe { pattern.DocumentRange().ok()?.GetText(LONGEST_DOCUMENT) }.ok()?;
    Some(clean_text(&raw.to_string()))
}

fn full_text_bounded(
    pattern: &IUIAutomationTextPattern,
    max_chars: usize,
) -> Option<(String, usize, bool)> {
    let all = all_text(pattern)?;
    let total = all.chars().count();
    if total <= max_chars {
        return Some((all, total, false));
    }
    let full: String = all.chars().take(max_chars).collect();
    Some((full, total, true))
}

/// Collect all individual UIA `GetVisibleRanges()` entries without a hard range cap.
pub(super) unsafe fn visible_ranges(
    pattern: &IUIAutomationTextPattern,
    max_chars: usize,
) -> Vec<String> {
    let mut items = Vec::new();
    unsafe {
        let Ok(ranges) = pattern.GetVisibleRanges() else {
            return items;
        };
        let Ok(count) = ranges.Length() else {
            return items;
        };
        let mut used = 0usize;
        for index in 0..count {
            let Ok(range) = ranges.GetElement(index) else {
                continue;
            };
            let remaining = max_chars.saturating_sub(used);
            if remaining == 0 {
                break;
            }
            if let Ok(chunk) = range.GetText(remaining as i32) {
                let text = clean_text(&chunk.to_string());
                if !text.trim().is_empty() {
                    used += text.chars().count();
                    items.push(text);
                }
            }
        }
    }
    items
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
    fn preserves_visible_and_offscreen_boundary_in_document_order() {
        let vis = vec![
            "First visible line".to_string(),
            "Second visible line".to_string(),
        ];
        let full = "First visible line\nSecond visible line\nOffscreen footer line".to_string();
        let page = assemble_page_text(vis, full.clone(), full.chars().count(), false);
        assert!(page.has_offscreen());
        assert_eq!(page.visible_offset, Some(0));
        assert_eq!(
            page.visible_only(100),
            "First visible line\nSecond visible line"
        );
        let told = page.told(500);
        let vis_pos = told.find("[Visible on screen now]").unwrap();
        let off_pos = told
            .find("[Off-screen — NOT currently visible on screen]")
            .unwrap();
        assert!(vis_pos < off_pos);
        assert!(told[..off_pos].contains("First visible line"));
        assert!(told[off_pos..].contains("Offscreen footer line"));
    }

    #[test]
    fn visible_only_and_truncated_full_behave_honestly() {
        let vis_only = assemble_page_text(vec!["Only visible".into()], String::new(), 0, false);
        assert!(!vis_only.has_offscreen());
        assert_eq!(vis_only.visible_only(100), "Only visible");

        let truncated = assemble_page_text(vec!["Top".into()], "Top".into(), 500, true);
        assert!(truncated.has_offscreen());
        assert!(truncated.told(200).contains("characters 0 to 3 of 500:"));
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
