//! Everything that a window reports, also what is out of view, with a hold on
//! each thing, so that a program can use it later without the mouse.

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::core::{BSTR, Interface};

use super::capture::Area;
use super::matching::plain;
use super::windows::Window;
use super::{Eyes, cached};

/// A long page has thousands of things.
const ANSWERS_WITHIN_MS: u32 = 4_000;
const MOST_ELEMENTS: usize = 3_000;
const MOST_WORDS: usize = 300;
/// A page that is still being built has almost nothing in it.
const FEW: usize = 3;
const ASK_AGAIN_AFTER: Duration = Duration::from_millis(250);

const KINDS: [(UIA_CONTROLTYPE_ID, &str); 26] = [
    (UIA_ButtonControlTypeId, "button"),
    (UIA_SplitButtonControlTypeId, "button"),
    (UIA_HyperlinkControlTypeId, "link"),
    (UIA_EditControlTypeId, "edit"),
    (UIA_ImageControlTypeId, "picture"),
    (UIA_TextControlTypeId, "text"),
    (UIA_TabItemControlTypeId, "tab"),
    (UIA_ListItemControlTypeId, "list item"),
    (UIA_TreeItemControlTypeId, "tree item"),
    (UIA_DataItemControlTypeId, "row"),
    (UIA_MenuItemControlTypeId, "menu item"),
    (UIA_CheckBoxControlTypeId, "checkbox"),
    (UIA_RadioButtonControlTypeId, "option"),
    (UIA_ComboBoxControlTypeId, "dropdown"),
    (UIA_SliderControlTypeId, "slider"),
    (UIA_SpinnerControlTypeId, "number"),
    (UIA_ProgressBarControlTypeId, "progress"),
    (UIA_HeaderItemControlTypeId, "column header"),
    (UIA_DocumentControlTypeId, "document"),
    (UIA_ListControlTypeId, "list"),
    (UIA_TableControlTypeId, "table"),
    (UIA_DataGridControlTypeId, "table"),
    (UIA_TreeControlTypeId, "tree"),
    (UIA_GroupControlTypeId, "group"),
    (UIA_CustomControlTypeId, "item"),
    (UIA_StatusBarControlTypeId, "status"),
];

/// Other words for the same kinds, as Windows and the web call them.
const SAME: [(&str, &str); 15] = [
    ("hyperlink", "link"),
    ("image", "picture"),
    ("img", "picture"),
    ("photo", "picture"),
    ("input", "edit"),
    ("field", "edit"),
    ("textfield", "edit"),
    ("textbox", "edit"),
    ("combobox", "dropdown"),
    ("radiobutton", "option"),
    ("tabitem", "tab"),
    ("dataitem", "row"),
    ("spinner", "number"),
    ("progressbar", "progress"),
    ("label", "text"),
];

const READ: [UIA_PROPERTY_ID; 12] = [
    UIA_NamePropertyId,
    UIA_LegacyIAccessibleDescriptionPropertyId,
    UIA_HelpTextPropertyId,
    UIA_ControlTypePropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_ValueValuePropertyId,
    UIA_RangeValueValuePropertyId,
];

/// What a program asks for.
#[derive(Debug, Default)]
pub(in crate::overlay::computer_control) struct Wanted {
    kinds: Vec<&'static str>,
    name: Words,
    in_view: bool,
}

/// Words that a name has to contain, or a pattern with `*` and `?`.
#[derive(Debug, Default, PartialEq)]
pub(in crate::overlay::computer_control) struct Words(Vec<String>);

impl Words {
    pub(in crate::overlay::computer_control) fn new(asked: &str) -> Self {
        let parts = asked.split(['*', '?']).map(plain);
        Self(parts.filter(|part| !part.is_empty()).collect())
    }

    /// Every part, in this order. No words fit everything.
    pub(in crate::overlay::computer_control) fn fit(&self, name: &str) -> bool {
        let name = plain(name);
        let mut rest = name.as_str();
        self.0.iter().all(|part| match rest.find(part.as_str()) {
            Some(at) => {
                rest = &rest[at + part.len()..];
                true
            }
            None => false,
        })
    }
}

impl Wanted {
    pub(in crate::overlay::computer_control) fn new(
        kind: &str,
        name: &str,
        in_view: bool,
    ) -> Result<Self> {
        let kinds = kind
            .split([',', '|'])
            .map(str::trim)
            .filter(|kind| !matches!(*kind, "" | "*"))
            .map(kind_called)
            .collect::<Result<_>>()?;
        Ok(Self {
            kinds,
            name: Words::new(name),
            in_view,
        })
    }
}

fn kind_called(asked: &str) -> Result<&'static str> {
    let bare = |word: &str| -> String {
        let letters = word.chars().filter(|letter| letter.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let wanted = bare(asked);
    let known = |wanted: &str| {
        let mut kinds = KINDS.iter().map(|(_, kind)| *kind);
        kinds.find(|kind| bare(kind) == wanted)
    };
    let single = wanted.strip_suffix('s').unwrap_or(&wanted);
    [wanted.as_str(), single]
        .into_iter()
        .find_map(|word| {
            let other = SAME.iter().find(|(from, _)| *from == word);
            known(other.map_or(word, |(_, to)| to))
        })
        .ok_or_else(|| {
            let mut all: Vec<&str> = KINDS.iter().map(|(_, kind)| *kind).collect();
            all.dedup();
            anyhow!(
                "there is no kind {asked:?}. The kinds are {}",
                all.join(", ")
            )
        })
}

/// One thing in a window.
pub(in crate::overlay::computer_control) struct Element {
    pub name: String,
    pub kind: &'static str,
    /// What a field holds, or where a link leads.
    pub value: String,
    pub state: &'static str,
    pub area: Area,
    pub in_view: bool,
    pub hold: Hold,
}

/// How one thing is found again, wherever it has moved to.
#[derive(Clone)]
pub(in crate::overlay::computer_control) struct Hold {
    element: IUIAutomationElement,
    pub window: isize,
}

/// What can be done with a thing without the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::overlay::computer_control) enum Use {
    Press,
    Select,
    Toggle,
    Expand,
    Collapse,
    Reveal,
    Focus,
}

impl Use {
    pub(in crate::overlay::computer_control) fn called(asked: &str) -> Option<Self> {
        Some(match asked.to_lowercase().as_str() {
            "press" | "click" | "invoke" | "open" | "activate" => Self::Press,
            "select" | "choose" => Self::Select,
            "toggle" | "check" | "uncheck" => Self::Toggle,
            "expand" => Self::Expand,
            "collapse" => Self::Collapse,
            "reveal" | "scroll" | "show" | "scrollintoview" => Self::Reveal,
            "focus" => Self::Focus,
            _ => return None,
        })
    }
}

impl Eyes {
    /// The things in `window` that fit, in reading order, and whether there are more.
    pub(in crate::overlay::computer_control) fn elements(
        &self,
        window: &Window,
        wanted: &Wanted,
    ) -> Result<(Vec<Element>, bool)> {
        #[cfg(test)]
        crate::overlay::computer_control::hands::fence::check_window(window)?;
        let _patient = self.reader.waiting(ANSWERS_WITHIN_MS);
        let found = self.read_elements(window, wanted)?;
        if found.0.len() >= FEW {
            return Ok(found);
        }
        // Many programs build their list only after the first question.
        std::thread::sleep(ASK_AGAIN_AFTER);
        self.read_elements(window, wanted)
    }

    fn read_elements(&self, window: &Window, wanted: &Wanted) -> Result<(Vec<Element>, bool)> {
        let automation = &self.reader.automation;
        let handle = window.handle();
        unsafe {
            let request = automation.CreateCacheRequest()?;
            for property in READ {
                request.AddProperty(property)?;
            }
            let kinds = KINDS
                .iter()
                .filter(|(_, kind)| wanted.kinds.is_empty() || wanted.kinds.contains(kind))
                .map(|(id, _)| {
                    automation
                        .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(id.0))
                        .map(Some)
                })
                .collect::<windows::core::Result<Vec<_>>>()?;
            let condition = match &kinds[..] {
                [Some(only)] => only.clone(),
                _ => automation
                    .CreateOrConditionFromNativeArray(&kinds)?
                    .cast()?,
            };
            let root = automation.ElementFromHandle(handle)?;
            let found = root
                .FindAllBuildCache(TreeScope_Descendants, &condition, &request)
                .context("the window did not say in time what is in it")?;
            let mut elements = (0..found.Length()?)
                .filter_map(|index| read(found.GetElement(index).ok()?, window))
                .filter(|it| wanted.name.fit(&it.name) || wanted.name.fit(&it.value))
                .filter(|it| it.in_view || !wanted.in_view)
                // A group is only worth its name.
                .filter(|it| !it.name.is_empty() || !matches!(it.kind, "group" | "text"));
            let fitting: Vec<Element> = elements.by_ref().take(MOST_ELEMENTS).collect();
            let are_more = elements.next().is_some();
            Ok((fitting, are_more))
        }
    }

    /// All words of the page or document in `window`, or else what it names.
    pub(in crate::overlay::computer_control) fn text_of_window(
        &self,
        window: &Window,
    ) -> Result<String> {
        #[cfg(test)]
        crate::overlay::computer_control::hands::fence::check_window(window)?;
        if let Some(text) = self.document_text(window.handle())
            && !text.trim().is_empty()
        {
            return Ok(text);
        }
        let (all, _) = self.elements(window, &Wanted::default())?;
        let mut lines: Vec<String> = Vec::new();
        for element in all {
            let words = match element.kind {
                "edit" | "document" if !element.value.is_empty() => element.value,
                _ => element.name,
            };
            if !words.is_empty() && lines.last() != Some(&words) {
                lines.push(words);
            }
        }
        Ok(lines.join("\n"))
    }
}

fn read(element: IUIAutomationElement, window: &Window) -> Option<Element> {
    let kind_id = unsafe { element.CachedControlType() }.ok()?;
    let kind = KINDS.iter().find(|(id, _)| *id == kind_id)?.1;
    let area = Area::from_rect(unsafe { element.CachedBoundingRectangle() }.ok()?);
    let is_secret = cached::flag(&element, UIA_IsPasswordPropertyId) == Some(true);
    let value = match is_secret {
        true => String::new(),
        false => cached::text(&element, UIA_ValueValuePropertyId)
            .or_else(|| {
                let number = cached::number(&element, UIA_RangeValueValuePropertyId)?;
                Some(number.to_string())
            })
            .unwrap_or_default(),
    };
    let is_hidden = cached::flag(&element, UIA_IsOffscreenPropertyId) == Some(true);
    Some(Element {
        name: beginning(cached::name(&element)),
        kind,
        value: beginning(value),
        state: cached::state(&element),
        area,
        in_view: !is_hidden && !area.clipped_to(window.area).is_empty(),
        hold: Hold {
            element,
            window: window.handle_raw(),
        },
    })
}

fn beginning(words: String) -> String {
    match words.char_indices().nth(MOST_WORDS) {
        Some((end, _)) => format!("{}…", &words[..end]),
        None => words,
    }
}

impl Hold {
    /// Where it is now, and whether that can be seen. `None` once it is gone.
    pub(in crate::overlay::computer_control) fn place(&self) -> Option<(Area, bool)> {
        unsafe {
            let area = Area::from_rect(self.element.CurrentBoundingRectangle().ok()?);
            let is_hidden = self.element.CurrentIsOffscreen().ok()?.as_bool();
            Some((area, !is_hidden && !area.is_empty()))
        }
    }

    /// The state and the content after something was done with it.
    pub(in crate::overlay::computer_control) fn now(&self) -> Option<(&'static str, String)> {
        unsafe {
            if self.element.CurrentIsPassword().ok()?.as_bool() {
                return Some(("", String::new()));
            }
            let text = |property| {
                let value = self
                    .element
                    .GetCurrentPropertyValueEx(property, true)
                    .ok()?;
                BSTR::try_from(&value).ok().map(|text| text.to_string())
            };
            let number = |property| {
                let value = self
                    .element
                    .GetCurrentPropertyValueEx(property, true)
                    .ok()?;
                i32::try_from(&value).ok()
            };
            let flag = |property| {
                let value = self
                    .element
                    .GetCurrentPropertyValueEx(property, true)
                    .ok()?;
                bool::try_from(&value).ok()
            };
            let state = cached::state_of(
                number(UIA_ToggleToggleStatePropertyId),
                flag(UIA_SelectionItemIsSelectedPropertyId),
                number(UIA_ExpandCollapseExpandCollapseStatePropertyId),
            );
            let value = text(UIA_ValueValuePropertyId).unwrap_or_default();
            Some((state, beginning(value)))
        }
    }

    pub(in crate::overlay::computer_control) fn put_to_use(&self, how: Use) -> Result<()> {
        let done = match how {
            Use::Press => self
                .with(
                    UIA_InvokePatternId,
                    |it: IUIAutomationInvokePattern| unsafe { it.Invoke() },
                )
                .or_else(|| self.select())
                .or_else(|| self.toggle())
                .or_else(|| self.expand())
                .or_else(|| {
                    self.with(
                        UIA_LegacyIAccessiblePatternId,
                        |it: IUIAutomationLegacyIAccessiblePattern| unsafe { it.DoDefaultAction() },
                    )
                }),
            Use::Select => self.select(),
            Use::Toggle => self.toggle(),
            Use::Expand => self.expand(),
            Use::Collapse => self.with(
                UIA_ExpandCollapsePatternId,
                |it: IUIAutomationExpandCollapsePattern| unsafe { it.Collapse() },
            ),
            Use::Reveal => self.with(
                UIA_ScrollItemPatternId,
                |it: IUIAutomationScrollItemPattern| unsafe { it.ScrollIntoView() },
            ),
            Use::Focus => Some(unsafe { self.element.SetFocus() }),
        };
        match done {
            None => bail!("it cannot be used this way; use Send-Pointer or Send-Keys"),
            // The program may show a dialog and answer only once that is closed.
            Some(Err(error)) if error.code().0 as u32 == UIA_E_TIMEOUT => Ok(()),
            Some(done) => done.context("the program refused"),
        }
    }

    pub(in crate::overlay::computer_control) fn write(&self, text: &str) -> Result<()> {
        if unsafe { self.element.CurrentIsPassword() }.is_ok_and(|is_secret| is_secret.as_bool()) {
            bail!("this is a password field; the user has to fill it in");
        }
        self.with(UIA_ValuePatternId, |it: IUIAutomationValuePattern| unsafe {
            if it.CurrentIsReadOnly()?.as_bool() {
                return Err(windows::Win32::Foundation::E_ACCESSDENIED.into());
            }
            it.SetValue(&BSTR::from(text))
        })
        .context("it takes no text this way; press it and use Send-Keys -Text")?
        .context("the field did not take the text; press it and use Send-Keys -Text")
    }

    fn select(&self) -> Option<windows::core::Result<()>> {
        self.with(
            UIA_SelectionItemPatternId,
            |it: IUIAutomationSelectionItemPattern| unsafe { it.Select() },
        )
    }

    fn toggle(&self) -> Option<windows::core::Result<()>> {
        self.with(
            UIA_TogglePatternId,
            |it: IUIAutomationTogglePattern| unsafe { it.Toggle() },
        )
    }

    fn expand(&self) -> Option<windows::core::Result<()>> {
        self.with(
            UIA_ExpandCollapsePatternId,
            |it: IUIAutomationExpandCollapsePattern| unsafe { it.Expand() },
        )
    }

    fn with<T: Interface>(
        &self,
        pattern: UIA_PATTERN_ID,
        go: impl FnOnce(T) -> windows::core::Result<()>,
    ) -> Option<windows::core::Result<()>> {
        let pattern = unsafe { self.element.GetCurrentPatternAs::<T>(pattern) }.ok()?;
        Some(go(pattern))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_fits_by_its_words_whatever_lies_between_the_stars() {
        assert!(Words::new("").fit("anything") && Words::new("*").fit(""));
        assert!(Words::new("two").fit("One TWO three"));
        assert!(Words::new("one*three").fit("One two three"));
        assert!(!Words::new("three*one").fit("One two three"));
        assert!(!Words::new("four").fit("One two three"));
    }

    #[test]
    fn a_kind_is_known_by_its_other_names_too() {
        for (asked, kind) in [
            ("Image", "picture"),
            ("pictures", "picture"),
            ("ListItem", "list item"),
            ("menu item", "menu item"),
            ("Hyperlink", "link"),
            ("textbox", "edit"),
        ] {
            assert_eq!(kind_called(asked).unwrap(), kind, "{asked}");
        }
        let problem = kind_called("banana").unwrap_err().to_string();
        assert!(problem.contains("banana") && problem.contains("picture"));
        assert_eq!(Wanted::new("*", "", false).unwrap().kinds.len(), 0);
        assert_eq!(Wanted::new("tab, link", "", false).unwrap().kinds.len(), 2);
    }

    #[test]
    fn long_words_are_cut_where_a_letter_ends() {
        let long = beginning("가".repeat(400));
        assert_eq!(long.chars().count(), MOST_WORDS + 1);
        assert_eq!(beginning("short".to_string()), "short");
    }

    /// The taskbar is always there. Only counts are looked at.
    #[test]
    fn everything_in_a_window_can_be_found_again() {
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        let Ok(taskbar) = (unsafe { FindWindowW(windows::core::w!("Shell_TrayWnd"), None) }) else {
            return;
        };
        let eyes = Eyes::new().unwrap();
        let window = super::super::windows::describe(taskbar);
        let (all, _) = eyes.elements(&window, &Wanted::default()).unwrap();
        let wanted = Wanted::new("button", "", false).unwrap();
        let (buttons, _) = eyes.elements(&window, &wanted).unwrap();
        assert!(buttons.iter().all(|it| it.kind == "button"));
        assert!(buttons.len() <= all.len());
        let there = buttons.iter().filter(|it| it.hold.place().is_some());
        assert!(there.count() * 10 >= buttons.len() * 8);
    }
}
