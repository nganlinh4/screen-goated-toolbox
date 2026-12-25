//! Existing application tabs. Keep the live UI Automation identity on the
//! worker thread from lookup through selection and readback: a tab is its live
//! element, whatever its title says by now.

use anyhow::{Result, ensure};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationSelectionItemPattern, TreeScope_Descendants,
    UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_NamePropertyId,
    UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
};

use super::{Eyes, Window};

pub(in crate::overlay::computer_control) struct Tab {
    pub name: String,
    element: IUIAutomationElement,
}

impl Tab {
    fn selection(&self) -> Result<IUIAutomationSelectionItemPattern> {
        unsafe {
            ensure!(self.element.CurrentControlType()? == UIA_TabItemControlTypeId);
            ensure!(self.element.CurrentIsEnabled()?.as_bool());
            Ok(self
                .element
                .GetCurrentPatternAs(UIA_SelectionItemPatternId)?)
        }
    }

    pub(in crate::overlay::computer_control) fn selected(&self) -> Result<bool> {
        Ok(unsafe { self.selection()?.CurrentIsSelected()?.as_bool() })
    }

    pub(in crate::overlay::computer_control) fn select(&self) -> Result<()> {
        unsafe { self.selection()?.Select()? };
        Ok(())
    }

    pub(in crate::overlay::computer_control) fn is_gone(&self) -> bool {
        unsafe {
            self.element.CurrentControlType() != Ok(UIA_TabItemControlTypeId)
                || !self
                    .element
                    .CurrentName()
                    .is_ok_and(|name| may_be_same_tab(&name.to_string(), &self.name))
        }
    }
}

/// A title without the leading count of unread things, like `(1) `, which comes
/// and goes while it stays the same page.
pub(in crate::overlay::computer_control) fn strip_tab_status(name: &str) -> &str {
    let name = name.trim();
    match name
        .strip_prefix('(')
        .and_then(|rest| rest.split_once(") "))
    {
        Some((count, title))
            if !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            title.trim_start()
        }
        _ => name,
    }
}

/// Some programs give the element of a closed tab to the next one. Browsers
/// write their own remarks behind the title, in the user's language, so only its
/// first part tells one tab from another.
fn may_be_same_tab(current: &str, recorded: &str) -> bool {
    let first_part = |name| strip_tab_status(name).split(" - ").next();
    first_part(current) == first_part(recorded)
}

impl Eyes {
    pub(in crate::overlay::computer_control) fn tabs(&self, window: &Window) -> Result<Vec<Tab>> {
        let automation = &self.reader.automation;
        unsafe {
            let root = automation.ElementFromHandle(window.handle())?;
            let condition = automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_TabItemControlTypeId.0),
            )?;
            let cache = automation.CreateCacheRequest()?;
            cache.AddProperty(UIA_NamePropertyId)?;
            let found = root.FindAllBuildCache(TreeScope_Descendants, &condition, &cache)?;
            let mut tabs = Vec::new();
            for index in 0..found.Length()? {
                let element = found.GetElement(index)?;
                let name = element.CachedName()?.to_string();
                if !name.trim().is_empty() {
                    tabs.push(Tab { name, element });
                }
            }
            Ok(tabs)
        }
    }

    pub(in crate::overlay::computer_control) fn owns_tab(
        &self,
        window: &Window,
        tab: &Tab,
    ) -> bool {
        belongs_to_window(&self.reader.automation, window, &tab.element).unwrap_or(false)
    }
}

/// Exclude tab-like controls inside documents. Only accept an unbroken
/// parent chain to the exact window being activated.
fn belongs_to_window(
    automation: &IUIAutomation,
    window: &Window,
    tab: &IUIAutomationElement,
) -> Result<bool> {
    unsafe {
        let root = automation.ElementFromHandle(window.handle())?;
        let walker = automation.ControlViewWalker()?;
        let mut node = tab.clone();
        for _ in 0..64 {
            node = walker.GetParentElement(&node)?;
            if automation.CompareElements(&root, &node)?.as_bool() {
                return Ok(true);
            }
            if node.CurrentControlType()? == UIA_DocumentControlTypeId {
                return Ok(false);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unread_count_is_no_part_of_the_title() {
        assert_eq!(strip_tab_status("(3) Example"), "Example");
        assert_eq!(strip_tab_status("(New) Example"), "(New) Example");
        assert_eq!(strip_tab_status("Example (3) "), "Example (3)");
    }

    #[test]
    fn remarks_behind_a_title_do_not_make_it_another_tab_in_any_language() {
        assert!(may_be_same_tab("Example - 비활성 탭", "(1) Example"));
        assert!(may_be_same_tab("Example", "Example - Thẻ không hoạt động"));
        assert!(!may_be_same_tab("Other Page", "Example"));
    }
}
