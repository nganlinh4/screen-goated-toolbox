//! Document/page text preserving exact document order, character offsets, and
//! in-place visible vs off-screen markers when viewport ranges match `full`.

use serde::{Deserialize, Serialize};

use crate::eyes_shared::page_text::{filter_by_query, truncate_chars};

const VISIBLE_HEADER: &str = "[Visible on screen now]";
const OFFSCREEN_HEADER: &str = "[Off-screen — NOT currently visible on screen]";

/// Text of the foreground document or page with optional in-place viewport markers.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageText {
    /// Text currently inside the visible viewport (joined fallback when ranges are absent).
    pub visible: String,
    /// Individual visible ranges in document order (e.g. UIA `GetVisibleRanges()`).
    #[serde(default)]
    pub visible_ranges: Vec<String>,
    /// Complete loaded document/page text (starting at character offset `from`).
    pub full: String,
    /// Start character offset of `full` within the whole document.
    #[serde(default)]
    pub from: usize,
    /// Start character offset of the first matched visible span within `full`.
    pub visible_offset: Option<usize>,
    /// Total characters in the full document before truncation.
    pub total: usize,
    pub truncated: bool,
}

impl PageText {
    /// Build a `PageText` where the platform exposes only viewport-visible text.
    pub fn from_visible_only(visible: impl Into<String>) -> Self {
        let visible = visible.into();
        let total = visible.chars().count();
        let visible_ranges = if visible.trim().is_empty() {
            Vec::new()
        } else {
            vec![visible.clone()]
        };
        Self {
            full: visible.clone(),
            from: 0,
            visible_offset: (!visible.is_empty()).then_some(0),
            visible_ranges,
            visible,
            total,
            truncated: false,
        }
    }

    /// Build a `PageText` from a single joined visible string and full document text.
    pub fn from_visible_and_full(
        visible: impl Into<String>,
        full: impl Into<String>,
        total: usize,
        truncated: bool,
    ) -> Self {
        let visible = visible.into();
        let full = full.into();
        let ranges = if visible.trim().is_empty() {
            Vec::new()
        } else if full.contains(visible.trim()) {
            vec![visible]
        } else {
            visible
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(str::to_string)
                .collect()
        };
        Self::from_visible_ranges_and_full(ranges, full, total, truncated)
    }

    /// Build a `PageText` from individual visible ranges (matched one by one in document
    /// order) and the full document text.
    pub fn from_visible_ranges_and_full(
        visible_ranges: Vec<String>,
        full: impl Into<String>,
        total: usize,
        truncated: bool,
    ) -> Self {
        let full = full.into();
        let visible_ranges: Vec<String> = visible_ranges
            .into_iter()
            .filter(|range| !range.trim().is_empty())
            .collect();
        let visible = visible_ranges.join("\n");
        let full_chars = full.chars().count();
        let effective_total = total.max(full_chars);
        let spans = locate_visible_spans(&full, &visible_ranges, &visible);
        let visible_offset = spans
            .first()
            .map(|(start, _)| full[..*start].chars().count());
        Self {
            visible,
            visible_ranges,
            full,
            from: 0,
            visible_offset,
            total: effective_total,
            truncated: truncated || effective_total > full_chars,
        }
    }

    /// Slice a full document string starting at character offset `from`, preserving `from`
    /// and `total` so callers can read further with `from=N`.
    pub fn cut(all: &str, from: usize, max_chars: usize) -> Self {
        let total = all.chars().count();
        let full: String = all.chars().skip(from).take(max_chars).collect();
        let end = from.saturating_add(full.chars().count());
        Self {
            visible: String::new(),
            visible_ranges: Vec::new(),
            full,
            from,
            visible_offset: None,
            total,
            truncated: end < total,
        }
    }

    /// Complete text available (preferring `full`, falling back to `visible`).
    pub fn as_str(&self) -> &str {
        if !self.full.is_empty() {
            &self.full
        } else {
            &self.visible
        }
    }

    pub fn is_empty(&self) -> bool {
        self.visible.is_empty() && self.full.is_empty()
    }

    /// `true` only when at least one visible range actually matched in `full` AND
    /// there is off-screen content (unmatched text in `full`, `from > 0`, `end < total`,
    /// or `truncated`).
    pub fn has_offscreen(&self) -> bool {
        if self.full.is_empty() {
            return false;
        }
        let spans = locate_visible_spans(&self.full, &self.visible_ranges, &self.visible);
        if spans.is_empty() {
            return false;
        }
        let has_unmatched = has_unmatched_text(&self.full, &spans);
        let end = self.from.saturating_add(self.full.chars().count());
        has_unmatched || self.from > 0 || end < self.total || self.truncated
    }

    /// Text strictly from matched visible ranges (or `visible` when unlocated), truncated.
    pub fn visible_only(&self, max_chars: usize) -> String {
        if !self.full.is_empty() {
            let spans = locate_visible_spans(&self.full, &self.visible_ranges, &self.visible);
            if !spans.is_empty() {
                let joined = spans
                    .into_iter()
                    .map(|(start, end)| self.full[start..end].trim())
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                return truncate_chars(&joined, max_chars).0;
            }
        }
        truncate_chars(&self.visible, max_chars).0
    }

    /// Lines matching `query` from the full available text, or the start when absent.
    pub fn about(&self, query: Option<&str>, max_chars: usize) -> String {
        let source = self.as_str();
        let filtered = query
            .map(|words| filter_by_query(source, words))
            .filter(|lines| !lines.is_empty());
        truncate_chars(filtered.as_deref().unwrap_or(source), max_chars).0
    }

    /// Format text for a model in exact document order with HEAD's character offsets and
    /// continuation hint. When no visible range can be located in `full`, emits a neutral
    /// block saying nothing about visibility.
    pub fn told(&self, max_chars: usize) -> String {
        if self.is_empty() {
            return String::new();
        }
        let text: String = self.as_str().chars().take(max_chars).collect();
        let end = self.from.saturating_add(text.chars().count());
        let effective_total = self.total.max(end);
        let rest = if end < effective_total {
            format!(
                "\nThe text goes on. read with from={end} gives the next part, read with query \
                 searches all of it."
            )
        } else {
            String::new()
        };
        let body = if !self.full.is_empty() && self.has_offscreen() {
            let spans = locate_visible_spans(&text, &self.visible_ranges, &self.visible);
            if spans.is_empty() {
                text
            } else {
                mark_in_place(&text, &spans)
            }
        } else {
            text
        };
        format!(
            "characters {} to {end} of {effective_total}:\n\"\"\"\n{body}\n\"\"\"{rest}",
            self.from
        )
    }
}

fn locate_visible_spans(
    full: &str,
    visible_ranges: &[String],
    visible: &str,
) -> Vec<(usize, usize)> {
    if full.is_empty() {
        return Vec::new();
    }
    if !visible_ranges.is_empty() {
        let needles = visible_ranges.iter().map(String::as_str);
        return match_needles_in_order(full, needles);
    }
    let trimmed = visible.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Some(byte_idx) = full.find(trimmed) {
        return vec![(byte_idx, byte_idx + trimmed.len())];
    }
    match_needles_in_order(full, visible.lines())
}

fn match_needles_in_order<'a>(
    full: &str,
    needles: impl Iterator<Item = &'a str>,
) -> Vec<(usize, usize)> {
    let mut cursor = 0usize;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for raw in needles {
        let needle = raw.trim();
        if needle.is_empty() {
            continue;
        }
        let Some(rel) = full[cursor..].find(needle) else {
            continue;
        };
        let start = cursor + rel;
        let end = start + needle.len();
        if let Some(last) = spans.last_mut()
            && full[last.1..start].trim().is_empty()
        {
            last.1 = end;
        } else {
            spans.push((start, end));
        }
        cursor = end;
    }
    spans
}

fn has_unmatched_text(full: &str, spans: &[(usize, usize)]) -> bool {
    let mut cursor = 0usize;
    for &(start, end) in spans {
        if !full[cursor..start].trim().is_empty() {
            return true;
        }
        cursor = end;
    }
    !full[cursor..].trim().is_empty()
}

fn mark_in_place(text: &str, spans: &[(usize, usize)]) -> String {
    let mut blocks = Vec::new();
    let mut cursor = 0usize;
    for &(start, end) in spans {
        let before = text[cursor..start].trim();
        if !before.is_empty() {
            blocks.push(format!("{OFFSCREEN_HEADER}\n{before}"));
        }
        let shown = text[start..end].trim();
        if !shown.is_empty() {
            blocks.push(format!("{VISIBLE_HEADER}\n{shown}"));
        }
        cursor = end;
    }
    let after = text[cursor..].trim();
    if !after.is_empty() {
        blocks.push(format!("{OFFSCREEN_HEADER}\n{after}"));
    }
    blocks.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_only_page_has_no_offscreen_section() {
        let page = PageText::from_visible_only("Heading\nBody line");
        assert!(!page.has_offscreen());
        assert_eq!(page.visible_offset, Some(0));
        assert_eq!(page.visible_only(100), "Heading\nBody line");
        let told = page.told(200);
        assert!(told.starts_with("characters 0 to 17 of 17:"), "{told}");
        assert!(!told.contains(OFFSCREEN_HEADER), "{told}");
    }

    #[test]
    fn multi_range_visible_text_is_marked_in_place_in_document_order() {
        let full = "Header above\nFirst visible\nGap in middle\nSecond visible\nFooter below";
        let ranges = vec!["First visible".to_string(), "Second visible".to_string()];
        let page =
            PageText::from_visible_ranges_and_full(ranges, full, full.chars().count(), false);

        assert!(page.has_offscreen());
        assert_eq!(page.visible_offset, Some(13));
        assert_eq!(page.visible_only(100), "First visible\nSecond visible");

        let told = page.told(500);
        assert!(told.starts_with("characters 0 to "), "{told}");
        let p_header = told.find("Header above").unwrap();
        let p_first = told.find("First visible").unwrap();
        let p_gap = told.find("Gap in middle").unwrap();
        let p_second = told.find("Second visible").unwrap();
        let p_footer = told.find("Footer below").unwrap();
        assert!(p_header < p_first && p_first < p_gap && p_gap < p_second && p_second < p_footer);
        assert_eq!(told.matches(VISIBLE_HEADER).count(), 2);
        assert_eq!(told.matches(OFFSCREEN_HEADER).count(), 3);
    }

    #[test]
    fn unmatched_or_empty_visible_ranges_use_neutral_label_without_false_offscreen_claim() {
        let unmatched = PageText::from_visible_ranges_and_full(
            vec!["Completely different line".to_string()],
            "Alpha\nBeta\nGamma",
            16,
            false,
        );
        assert!(!unmatched.has_offscreen());
        let told = unmatched.told(200);
        assert_eq!(
            told,
            "characters 0 to 16 of 16:\n\"\"\"\nAlpha\nBeta\nGamma\n\"\"\""
        );
        assert!(!told.contains("NOT currently visible"));
        assert!(!told.contains(OFFSCREEN_HEADER));

        let empty = PageText::cut("Alpha\nBeta\nGamma", 0, 100);
        assert!(!empty.has_offscreen());
        let empty_told = empty.told(200);
        assert_eq!(
            empty_told,
            "characters 0 to 16 of 16:\n\"\"\"\nAlpha\nBeta\nGamma\n\"\"\""
        );
        assert!(!empty_told.contains("NOT currently visible"));
    }

    #[test]
    fn cut_preserves_from_total_and_restores_continuation_hint() {
        let part = PageText::cut("abcdefgh", 2, 4);
        assert_eq!(part.from, 2);
        assert_eq!(part.total, 8);
        assert_eq!(
            part.told(100),
            "characters 2 to 6 of 8:\n\"\"\"\ncdef\n\"\"\"\nThe text goes on. read with from=6 \
             gives the next part, read with query searches all of it."
        );
        assert!(part.told(1).contains("characters 2 to 3 of 8"));
        assert_eq!(
            PageText::cut("한글", 0, 4).told(100),
            "characters 0 to 2 of 2:\n\"\"\"\n한글\n\"\"\""
        );
        assert!(PageText::cut("abc", 3, 4).is_empty());
    }

    #[test]
    fn truncated_matching_viewport_still_flags_offscreen_content() {
        let page = PageText::from_visible_and_full("First chunk", "First chunk", 500, true);
        assert!(page.has_offscreen());
        let told = page.told(200);
        assert!(told.starts_with("characters 0 to 11 of 500:"), "{told}");
        assert!(told.contains(VISIBLE_HEADER), "{told}");
        assert!(
            told.contains("read with from=11 gives the next part"),
            "{told}"
        );
    }

    #[test]
    fn utf8_offset_counts_characters_not_bytes() {
        let full = "가나다\n보이는 영역\n다음 내용";
        let page =
            PageText::from_visible_and_full("보이는 영역", full, full.chars().count(), false);
        assert_eq!(page.visible_offset, Some(4));
        assert!(page.has_offscreen());
        let told = page.told(200);
        let p_before = told.find("가나다").unwrap();
        let p_vis = told.find("보이는 영역").unwrap();
        let p_after = told.find("다음 내용").unwrap();
        assert!(p_before < p_vis && p_vis < p_after);
    }
}
