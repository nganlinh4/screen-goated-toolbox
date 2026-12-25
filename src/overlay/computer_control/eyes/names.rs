//! Every control in a window, read from Windows accessibility in one request.
//!
//! One cached request returns names, places and states together. Asking for
//! them one by one would be a separate call into the app per control.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance};
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayUnaccessData};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::core::{BSTR, Interface};

use super::Spot;
use super::capture::Area;
use super::focus::{Focus, text_of};
use super::tick::Tick;
use crate::com_scope::ComScope;
use crate::win_raii::lock_unpoisoned;

/// An app that does not answer in this time is read as having no names, and
/// the model works from the picture.
const CONNECT_MS: u32 = 400;
const ANSWER_MS: u32 = 1200;
/// Some apps build their control tree only after the first question.
const START_ATTEMPTS: u32 = 5;
const START_PAUSE: Duration = Duration::from_millis(40);
const FIRST_CONTACT_PAUSE: Duration = Duration::from_millis(250);
const FEW_CONTROLS: usize = 25;
const MOST_CONTROLS: i32 = 1500;
const MOST_TEXTS: i32 = 5000;
const MOST_HINT_CHARS: usize = 90;
/// How many things around the words on a control may still be that control.
const MOST_LAYERS: usize = 6;

const KINDS: [(UIA_CONTROLTYPE_ID, &str); 18] = [
    (UIA_TabItemControlTypeId, "tab"),
    (UIA_EditControlTypeId, "text field"),
    (UIA_ComboBoxControlTypeId, "dropdown"),
    (UIA_ButtonControlTypeId, "button"),
    (UIA_SplitButtonControlTypeId, "button"),
    (UIA_HyperlinkControlTypeId, "link"),
    (UIA_CheckBoxControlTypeId, "checkbox"),
    (UIA_RadioButtonControlTypeId, "option"),
    (UIA_SliderControlTypeId, "slider"),
    (UIA_SpinnerControlTypeId, "number field"),
    (UIA_MenuItemControlTypeId, "menu item"),
    (UIA_DocumentControlTypeId, "page"),
    (UIA_TreeItemControlTypeId, "tree item"),
    (UIA_ListItemControlTypeId, "list item"),
    (UIA_DataItemControlTypeId, "row"),
    (UIA_HeaderItemControlTypeId, "column header"),
    (UIA_CustomControlTypeId, "item"),
    (UIA_TextControlTypeId, "text"),
];

const READ: [UIA_PROPERTY_ID; 14] = [
    UIA_NamePropertyId,
    UIA_LegacyIAccessibleDescriptionPropertyId,
    UIA_HelpTextPropertyId,
    UIA_ControlTypePropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
];

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::overlay::computer_control) struct Control {
    pub name: String,
    /// A plain word for the model; empty for containers.
    pub kind: &'static str,
    /// Position of the kind in the list shown to the model.
    pub rank: usize,
    pub area: Area,
    pub enabled: bool,
    pub password: bool,
    pub focused: bool,
    pub state: &'static str,
    /// Whether Windows accessibility exposes this control as directly actionable
    /// (excludes static non-selectable, non-invokable table cells/rows).
    pub actionable: bool,
    /// Which one it is among others with the same name, as long as it exists.
    /// 0 when its program does not tell.
    pub mark: u64,
}

/// The accessibility client of one thread, with bounded waits.
pub(super) struct Reader {
    pub(super) automation: IUIAutomation,
    request: IUIAutomationCacheRequest,
    listed: IUIAutomationCondition,
    visible: IUIAutomationCondition,
    /// Listed controls together with the named groups they belong to.
    grouped: IUIAutomationCondition,
    // Declared last: the interfaces above must be released first.
    _com: ComScope,
}

impl Reader {
    /// Windows fails at random when several threads start accessibility at the
    /// same moment, so they take turns, and a failed start is repeated.
    pub(super) fn new() -> Result<Self> {
        static STARTING: Mutex<()> = Mutex::new(());
        let _turn = lock_unpoisoned(&STARTING);
        let mut attempt = 1;
        loop {
            match Self::start() {
                Err(_) if attempt < START_ATTEMPTS => attempt += 1,
                result => return result,
            }
            std::thread::sleep(START_PAUSE);
        }
    }

    fn start() -> Result<Self> {
        let com = ComScope::enter(COINIT_MULTITHREADED)?;
        unsafe {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                    .context("start Windows accessibility")?;
            if let Ok(bounded) = automation.cast::<IUIAutomation2>() {
                let _ = bounded.SetConnectionTimeout(CONNECT_MS);
                let _ = bounded.SetTransactionTimeout(ANSWER_MS);
            }
            let request = automation.CreateCacheRequest()?;
            for property in READ {
                request.AddProperty(property)?;
            }
            // Values come from the cache, so no live element is needed.
            request.SetAutomationElementMode(AutomationElementMode_None)?;
            let kinds = KINDS
                .iter()
                .filter(|(kind, _)| *kind != UIA_TextControlTypeId)
                .map(|(kind, _)| {
                    automation
                        .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
                        .map(Some)
                })
                .collect::<windows::core::Result<Vec<_>>>()?;
            let kinds = automation.CreateOrConditionFromNativeArray(&kinds)?;
            let visible = automation
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let listed = automation.CreateAndCondition(&kinds, &visible)?;
            let is_group = automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_GroupControlTypeId.0),
            )?;
            let has_no_name = automation
                .CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(BSTR::new()))?;
            let has_name = automation.CreateNotCondition(&has_no_name)?;
            let is_named_group = automation.CreateAndCondition(&is_group, &has_name)?;
            let kinds = automation.CreateOrCondition(&kinds, &is_named_group)?;
            let grouped = automation.CreateAndCondition(&kinds, &visible)?;
            Ok(Self {
                automation,
                request,
                listed,
                visible,
                grouped,
                _com: com,
            })
        }
    }

    /// The named controls of one window. A window met for the first time that
    /// shows almost nothing is asked once more.
    pub(super) fn controls(&self, window: HWND) -> Result<Vec<Control>> {
        self.read_window(window, &self.listed)
    }

    /// The same, with the named groups they belong to, which have no kind.
    pub(super) fn grouped_controls(&self, window: HWND) -> Result<Vec<Control>> {
        self.read_window(window, &self.grouped)
    }

    fn read_window(
        &self,
        window: HWND,
        condition: &IUIAutomationCondition,
    ) -> Result<Vec<Control>> {
        static MET: LazyLock<Mutex<HashSet<isize>>> = LazyLock::new(Mutex::default);
        let found = self.find(window, condition)?;
        let first_contact = lock_unpoisoned(&MET).insert(window.0 as isize);
        if !first_contact || found.len() >= FEW_CONTROLS {
            return Ok(found);
        }
        std::thread::sleep(FIRST_CONTACT_PAUSE);
        self.find(window, condition)
    }

    /// Anything visible whose name contains `text`, plain text included.
    pub(super) fn containing(&self, window: HWND, text: &str) -> Result<Vec<Control>> {
        let condition = unsafe {
            let named = self.automation.CreatePropertyConditionEx(
                UIA_NamePropertyId,
                &VARIANT::from(BSTR::from(text)),
                PropertyConditionFlags(
                    PropertyConditionFlags_IgnoreCase.0 | PropertyConditionFlags_MatchSubstring.0,
                ),
            )?;
            self.automation.CreateAndCondition(&named, &self.visible)?
        };
        self.find(window, &condition)
    }

    /// Where a window says that it shows text.
    pub(super) fn text_places(&self, window: HWND) -> Result<Vec<Area>> {
        unsafe {
            let request = self.automation.CreateCacheRequest()?;
            request.AddProperty(UIA_BoundingRectanglePropertyId)?;
            request.SetAutomationElementMode(AutomationElementMode_None)?;
            let is_text = self.automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_TextControlTypeId.0),
            )?;
            let condition = self
                .automation
                .CreateAndCondition(&is_text, &self.visible)?;
            let root = self.automation.ElementFromHandle(window)?;
            let found = root.FindAllBuildCache(TreeScope_Descendants, &condition, &request)?;
            Ok((0..found.Length()?.min(MOST_TEXTS))
                .filter_map(|index| found.GetElement(index).ok()?.CachedBoundingRectangle().ok())
                .map(Area::from_rect)
                .filter(|area| !area.is_empty())
                .collect())
        }
    }

    fn find(&self, window: HWND, condition: &IUIAutomationCondition) -> Result<Vec<Control>> {
        unsafe {
            let root = self.automation.ElementFromHandle(window)?;
            let found = root.FindAllBuildCache(TreeScope_Descendants, condition, &self.request)?;
            Ok((0..found.Length()?.min(MOST_CONTROLS))
                .filter_map(|index| found.GetElement(index).ok())
                .filter_map(|element| read(&element))
                .filter(|control| !control.name.is_empty() && !control.area.is_empty())
                .collect())
        }
    }

    /// The tick box, switch or button that stays pressed at this place.
    pub(super) fn tick(&self, window: HWND, spot: &Spot) -> Option<Tick> {
        // A box around a group holds other controls, which are not that box.
        let is_there = |place: Area| match spot.is_box() {
            true => place.clipped_to(spot.area) == spot.area,
            false => place == spot.area,
        };
        unsafe {
            let condition = self.automation.CreatePropertyCondition(
                UIA_IsTogglePatternAvailablePropertyId,
                &VARIANT::from(true),
            );
            let root = self.automation.ElementFromHandle(window).ok()?;
            let found = root.FindAll(TreeScope_Descendants, &condition.ok()?).ok()?;
            (0..found.Length().ok()?.min(MOST_CONTROLS))
                .filter_map(|index| found.GetElement(index).ok())
                .filter_map(|element| {
                    let place = Area::from_rect(element.CurrentBoundingRectangle().ok()?);
                    is_there(place).then_some((place, element))
                })
                .min_by_key(|(place, _)| i64::from(place.width) * i64::from(place.height))
                .and_then(|(_, element)| Tick::new(&element))
        }
    }

    /// Every control with all it says about itself, for experiments.
    #[cfg(test)]
    pub(super) fn everything(&self, window: HWND) -> Vec<String> {
        let list = || unsafe {
            let root = self.automation.ElementFromHandle(window)?;
            let found = root.FindAll(TreeScope_Descendants, &self.listed)?;
            let element = |index| {
                let element = found.GetElement(index).ok()?;
                let control = read(&element.BuildUpdatedCache(&self.request).ok()?)?;
                let says = [
                    UIA_ValueValuePropertyId,
                    UIA_HelpTextPropertyId,
                    UIA_FullDescriptionPropertyId,
                    UIA_LegacyIAccessibleDescriptionPropertyId,
                    UIA_LegacyIAccessibleHelpPropertyId,
                ]
                .map(|property| {
                    let value = element.GetCurrentPropertyValue(property).ok()?;
                    let text = BSTR::try_from(&value).ok()?.to_string();
                    (!text.is_empty()).then_some(text)
                });
                Some(format!("{control:?} says {says:?}"))
            };
            anyhow::Ok((0..found.Length()?).filter_map(element).collect())
        };
        list().unwrap_or_else(|error| vec![format!("{error:#}")])
    }

    pub(super) fn at(&self, (x, y): (i32, i32)) -> Option<Control> {
        unsafe {
            self.automation
                .ElementFromPointBuildCache(POINT { x, y }, &self.request)
                .ok()
                .as_ref()
                .and_then(read)
        }
    }

    /// What lies at a point and what that is a part of, from the inside out. The
    /// innermost thing is often only the words on a button.
    pub(super) fn around(&self, point: (i32, i32)) -> Vec<Control> {
        let Ok(walker) = (unsafe { self.automation.ControlViewWalker() }) else {
            return Vec::new();
        };
        let parent =
            |element: &IUIAutomationElement| unsafe { walker.GetParentElement(element).ok() };
        std::iter::successors(self.live_at(point), parent)
            .take(MOST_LAYERS)
            .filter_map(|element| unsafe { element.BuildUpdatedCache(&self.request) }.ok())
            .filter_map(|copy| read(&copy))
            .collect()
    }

    /// The live element at a point, which can be asked again later.
    pub(super) fn live_at(&self, (x, y): (i32, i32)) -> Option<IUIAutomationElement> {
        unsafe { self.automation.ElementFromPoint(POINT { x, y }).ok() }
    }

    /// The control that receives typed text, with the start of what it holds.
    /// The content of a password field is never read.
    pub(super) fn focused(&self) -> Option<Focus> {
        unsafe {
            let element = self.automation.GetFocusedElement().ok()?;
            let copy = element.BuildUpdatedCache(&self.request).ok()?;
            let control = read(&copy)?;
            let text = (!control.password).then(|| text_of(&element)).flatten();
            Some(Focus { control, text })
        }
    }
}

fn read(element: &IUIAutomationElement) -> Option<Control> {
    unsafe {
        let kind_id = element.CachedControlType().ok()?;
        let rank = KINDS.iter().position(|(id, _)| *id == kind_id);
        let kind = rank.map_or("", |rank| KINDS[rank].1);
        let state = state(element);
        let has_pattern = |property| {
            element
                .GetCachedPropertyValueEx(property, true)
                .ok()
                .and_then(|value| bool::try_from(&value).ok())
                .unwrap_or(false)
        };
        let actionable = match kind {
            "" | "page" | "text" => false,
            "row" => {
                state == "selected"
                    || has_pattern(UIA_IsInvokePatternAvailablePropertyId)
                    || has_pattern(UIA_IsSelectionItemPatternAvailablePropertyId)
            }
            _ => true,
        };
        Some(Control {
            name: name(element),
            kind,
            rank: rank.unwrap_or(KINDS.len()),
            area: Area::from_rect(element.CachedBoundingRectangle().ok()?),
            enabled: element
                .CachedIsEnabled()
                .is_ok_and(|enabled| enabled.as_bool()),
            password: element
                .CachedIsPassword()
                .is_ok_and(|password| password.as_bool()),
            focused: element
                .CachedHasKeyboardFocus()
                .is_ok_and(|focused| focused.as_bool()),
            state,
            actionable,
            mark: mark(element),
        })
    }
}

pub(super) fn is_kind(word: &str) -> bool {
    KINDS.iter().any(|(_, kind)| *kind == word)
}

/// Windows numbers every control, and delivers that number with the cached copy.
fn mark(element: &IUIAutomationElement) -> u64 {
    let numbers = || unsafe {
        let array = element.GetRuntimeId().ok()?;
        let mut start = std::ptr::null_mut();
        let numbers = SafeArrayAccessData(array, &mut start).ok().map(|()| {
            let length = (*array).rgsabound[0].cElements as usize;
            let numbers = std::slice::from_raw_parts(start.cast::<i32>(), length).to_vec();
            let _ = SafeArrayUnaccessData(array);
            numbers
        });
        let _ = SafeArrayDestroy(array);
        numbers.filter(|numbers| !numbers.is_empty())
    };
    numbers().map_or(0, |numbers| {
        let mut hasher = DefaultHasher::new();
        numbers.hash(&mut hasher);
        hasher.finish().max(1)
    })
}

/// Many a button with only an icon has no name, but says what it does.
fn name(element: &IUIAutomationElement) -> String {
    let said = |property| {
        let value = unsafe { element.GetCachedPropertyValueEx(property, true) }.ok()?;
        let text = BSTR::try_from(&value).ok()?.to_string();
        let words: Vec<&str> = text.split_whitespace().collect();
        (!words.is_empty()).then(|| words.join(" "))
    };
    said(UIA_NamePropertyId)
        .or_else(|| {
            let hint = said(UIA_LegacyIAccessibleDescriptionPropertyId)
                .or_else(|| said(UIA_HelpTextPropertyId))?;
            Some(hint.chars().take(MOST_HINT_CHARS).collect())
        })
        .unwrap_or_default()
}

fn state(element: &IUIAutomationElement) -> &'static str {
    let number = |property| unsafe {
        // `true` skips the default an unsupported property would report.
        element
            .GetCachedPropertyValueEx(property, true)
            .ok()
            .and_then(|value| i32::try_from(&value).ok())
    };
    let flag = |property| unsafe {
        element
            .GetCachedPropertyValueEx(property, true)
            .ok()
            .and_then(|value| bool::try_from(&value).ok())
    };
    match number(UIA_ToggleToggleStatePropertyId) {
        Some(on) if on == ToggleState_On.0 => return "on",
        Some(off) if off == ToggleState_Off.0 => return "off",
        _ => {}
    }
    if flag(UIA_SelectionItemIsSelectedPropertyId) == Some(true) {
        return "selected";
    }
    if number(UIA_ExpandCollapseExpandCollapseStatePropertyId)
        == Some(ExpandCollapseState_Expanded.0)
    {
        return "open";
    }
    ""
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The taskbar is always there. Only counts are looked at.
    #[test]
    fn every_control_keeps_a_mark_of_its_own() {
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        let Ok(taskbar) = (unsafe { FindWindowW(windows::core::w!("Shell_TrayWnd"), None) }) else {
            return;
        };
        let reader = Reader::new().unwrap();
        let marks = || -> Vec<u64> {
            let controls = reader.controls(taskbar).unwrap();
            controls.iter().map(|control| control.mark).collect()
        };
        let (first, again) = (marks(), marks());
        if first.is_empty() {
            return;
        }
        let known = first.iter().filter(|mark| again.contains(mark)).count();
        assert!(first.iter().all(|mark| *mark != 0));
        assert!(known * 10 >= first.len() * 8, "{known} of {}", first.len());
        let different: HashSet<&u64> = first.iter().collect();
        assert_eq!(different.len(), first.len());
    }

    #[test]
    fn many_threads_can_start_reading_at_once() {
        let threads: Vec<_> = (0..8)
            .map(|_| std::thread::spawn(|| Reader::new().map(drop)))
            .collect();
        for thread in threads {
            thread.join().unwrap().unwrap();
        }
    }
}
