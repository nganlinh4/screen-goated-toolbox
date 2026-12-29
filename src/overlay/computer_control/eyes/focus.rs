//! What the keyboard writes into, and the text that is there.

use windows::Win32::UI::Accessibility::*;

use super::Control;

/// Enough to recognize a text and to tell an empty document from a used one.
const MOST_CHARS: i32 = 400;

pub(in crate::overlay::computer_control) struct Focus {
    pub control: Control,
    pub text: Option<Text>,
}

impl Focus {
    /// Keys pressed on a button or a list entry do something else than write.
    /// Unknown kinds may take text: many programs draw their fields themselves.
    pub(in crate::overlay::computer_control) fn takes_text(&self) -> bool {
        match self.control.kind.as_str() {
            "button" | "checkbox" | "option" | "slider" | "menu item" | "tab" | "link"
            | "column header" => false,
            "list item" | "tree item" => self.text.is_some(),
            _ => true,
        }
    }

    /// Whether this certainly is a place to write, and not only perhaps.
    pub(in crate::overlay::computer_control) fn is_text_field(&self) -> bool {
        self.takes_text() && self.text.is_some()
    }
}

#[derive(Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct Text {
    /// The first characters of the whole.
    pub start: String,
    /// Up to the cursor. This is where typed text appears, also in the middle
    /// of a long document. Not every program tells.
    pub before_cursor: Option<String>,
    /// Whether the next key would replace all of it. Not every program tells.
    pub is_all_selected: Option<bool>,
}

impl Text {
    /// An extra UTF-16 unit distinguishes an exact value from a bounded prefix.
    pub(in crate::overlay::computer_control) fn complete(&self) -> Option<&str> {
        (self.start.encode_utf16().count() <= MOST_CHARS as usize).then_some(self.start.as_str())
    }

    pub(in crate::overlay::computer_control) fn can_check_insertion(&self, added: &str) -> bool {
        self.start
            .encode_utf16()
            .chain(added.encode_utf16())
            .take(MOST_CHARS as usize + 1)
            .count()
            <= MOST_CHARS as usize
    }

    /// Nothing but line ends counts as empty.
    pub(in crate::overlay::computer_control) fn is_empty(&self) -> bool {
        self.start.trim().is_empty()
    }

    /// The part that shows best what was just written.
    pub(in crate::overlay::computer_control) fn latest(&self) -> &str {
        self.before_cursor
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .unwrap_or(&self.start)
            .trim_end_matches(['\r', '\n'])
    }
}

pub(super) unsafe fn text_of(element: &IUIAutomationElement) -> Option<Text> {
    unsafe {
        if let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        {
            let start = pattern.DocumentRange().ok()?.GetText(MOST_CHARS + 1).ok()?;
            return Some(Text {
                start: start.to_string(),
                before_cursor: before_cursor(&pattern),
                is_all_selected: is_all_selected(&pattern),
            });
        }
        let value: IUIAutomationValuePattern =
            element.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
        let whole = value.CurrentValue().ok()?.to_string();
        Some(Text {
            start: whole.chars().take(MOST_CHARS as usize + 1).collect(),
            before_cursor: None,
            is_all_selected: None,
        })
    }
}

unsafe fn is_all_selected(pattern: &IUIAutomationTextPattern) -> Option<bool> {
    unsafe {
        let whole = pattern.DocumentRange().ok()?;
        let selected = pattern.GetSelection().ok()?.GetElement(0).ok()?;
        let [starts, ends] = [TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End]
            .map(|end| selected.CompareEndpoints(end, &whole, end));
        // The last line end often stays outside.
        Some(starts.ok()? <= 0 && ends.ok()? >= -1 && !selected.GetText(1).ok()?.is_empty())
    }
}

unsafe fn before_cursor(pattern: &IUIAutomationTextPattern) -> Option<String> {
    unsafe {
        let range = pattern.GetSelection().ok()?.GetElement(0).ok()?;
        range
            .MoveEndpointByRange(
                TextPatternRangeEndpoint_Start,
                &range,
                TextPatternRangeEndpoint_End,
            )
            .ok()?;
        range
            .MoveEndpointByUnit(
                TextPatternRangeEndpoint_Start,
                TextUnit_Character,
                -MOST_CHARS,
            )
            .ok()?;
        Some(range.GetText(MOST_CHARS).ok()?.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_entry_takes_text_only_while_it_is_edited() {
        let focus = |kind: &str, text: Option<&str>| Focus {
            control: Control {
                kind: kind.to_string(),
                ..Control::default()
            },
            text: text.map(|start| Text {
                start: start.to_string(),
                before_cursor: None,
                is_all_selected: None,
            }),
        };
        assert!(!focus("list item", None).takes_text());
        assert!(focus("list item", Some("old name")).takes_text());
        assert!(!focus("link", Some("https://example.com")).takes_text());
        assert!(focus("row", None).takes_text());
        assert!(focus("", None).takes_text());
    }

    #[test]
    fn the_text_at_the_cursor_tells_most() {
        let text = |before: Option<&str>| Text {
            start: "Chapter 1".to_string(),
            before_cursor: before.map(str::to_string),
            is_all_selected: None,
        };
        assert_eq!(text(Some("the end\r")).latest(), "the end");
        assert_eq!(text(Some("")).latest(), "Chapter 1");
        assert_eq!(text(None).latest(), "Chapter 1");
    }

    #[test]
    fn a_bounded_prefix_is_never_an_exact_value() {
        let mut text = Text {
            start: "a".repeat(MOST_CHARS as usize),
            before_cursor: None,
            is_all_selected: None,
        };
        assert!(text.complete().is_some());
        assert!(!text.can_check_insertion("b"));
        text.start.push('b');
        assert!(text.complete().is_none());
    }

    #[test]
    fn a_document_of_empty_lines_is_empty() {
        let text = Text {
            start: "\r\r".to_string(),
            before_cursor: None,
            is_all_selected: None,
        };
        assert!(text.is_empty());
    }
}
