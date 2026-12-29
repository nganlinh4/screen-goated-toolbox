//! What a cached copy of a control says about itself.

use windows::Win32::UI::Accessibility::*;
use windows::core::BSTR;

const MOST_HINT_CHARS: usize = 90;

// `true` skips the default that an unsupported property would report.

pub(super) fn number(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<i32> {
    let value = unsafe { element.GetCachedPropertyValueEx(property, true) }.ok()?;
    i32::try_from(&value).ok()
}

pub(super) fn flag(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<bool> {
    let value = unsafe { element.GetCachedPropertyValueEx(property, true) }.ok()?;
    bool::try_from(&value).ok()
}

/// The planner can distinguish a populated field without receiving the cached contents.
pub(super) fn has_value(element: &IUIAutomationElement) -> bool {
    let value = unsafe { element.GetCachedPropertyValueEx(UIA_ValueValuePropertyId, true) };
    value
        .ok()
        .and_then(|v| BSTR::try_from(&v).ok())
        .is_some_and(|s| !s.is_empty())
}

/// On one line, and nothing when it is empty.
pub(super) fn text(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<String> {
    let value = unsafe { element.GetCachedPropertyValueEx(property, true) }.ok()?;
    let text = BSTR::try_from(&value).ok()?.to_string();
    let words: Vec<&str> = text.split_whitespace().collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// Many a button with only an icon has no name, but says what it does.
pub(super) fn name(element: &IUIAutomationElement) -> String {
    text(element, UIA_NamePropertyId)
        .or_else(|| {
            let hint = text(element, UIA_LegacyIAccessibleDescriptionPropertyId)
                .or_else(|| text(element, UIA_HelpTextPropertyId))?;
            Some(hint.chars().take(MOST_HINT_CHARS).collect())
        })
        .unwrap_or_default()
}

pub(super) fn state(element: &IUIAutomationElement) -> &'static str {
    state_of(
        number(element, UIA_ToggleToggleStatePropertyId),
        flag(element, UIA_SelectionItemIsSelectedPropertyId),
        number(element, UIA_ExpandCollapseExpandCollapseStatePropertyId),
    )
}

pub(super) fn state_of(
    toggled: Option<i32>,
    is_selected: Option<bool>,
    expanded: Option<i32>,
) -> &'static str {
    match toggled {
        Some(on) if on == ToggleState_On.0 => "on",
        Some(off) if off == ToggleState_Off.0 => "off",
        _ if is_selected == Some(true) => "selected",
        _ if expanded == Some(ExpandCollapseState_Expanded.0) => "open",
        _ => "",
    }
}
