//! Which page a window shows, and searches that leave out all the others.
//!
//! A browser can go on reporting the page of a tab that is behind the one in
//! front, with places, as if it could be seen. Whoever takes that for the screen
//! reads, marks and clicks things that nobody sees.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;

use super::cached;
use super::capture::Area;
use super::matching::plain;
use super::names::{Reader, mark};
use super::windows as win;
use crate::overlay::computer_control::trace;

/// One look asks several times. The title is part of the question, so another tab
/// in front is noticed at once.
const KNOWN_FOR: Duration = Duration::from_millis(400);
/// Pages side by side are all shown. One that shares more than this with the page
/// in front is behind it.
const SAME_PLACE_FROM: f64 = 0.5;
/// A window title that is cut off still holds the beginning of the name.
const TELLING_CHARS: usize = 80;
/// How deep pages lie in each other at most.
const MOST_LAYERS: usize = 12;

/// A page or document that a window reports as visible.
#[derive(Clone)]
pub(super) struct Page {
    pub element: IUIAutomationElement,
    pub area: Area,
    /// What it holds as its value: the address, in a browser.
    pub value: Option<String>,
    name: String,
}

pub(super) struct Pages {
    /// Those that the window shows, with the ones inside them.
    pub shown: Vec<Page>,
    /// How many lie behind them.
    #[cfg(test)]
    behind: usize,
    /// All of the window but the pages behind, in reading order.
    parts: Vec<Part>,
}

/// A piece of a window: an element with all that is in it, or by itself.
struct Part {
    element: IUIAutomationElement,
    scope: TreeScope,
}

/// What the reader knows about one window for a moment.
pub(super) type Known = RefCell<Option<(isize, String, Instant, Rc<Pages>)>>;

impl Reader {
    /// The things in `window` that fit, in reading order, without those of a page
    /// behind the one that is shown.
    pub(super) fn search(
        &self,
        window: HWND,
        condition: &IUIAutomationCondition,
        request: &IUIAutomationCacheRequest,
    ) -> Result<Vec<IUIAutomationElement>> {
        let search = || {
            let mut found = Vec::new();
            for part in &self.pages(window)?.parts {
                found.extend(all_in(part, condition, request)?);
            }
            anyhow::Ok(found)
        };
        // A part that was known can be gone by now.
        search()
            .or_else(|_| {
                self.pages.take();
                search()
            })
            .context("the window did not say in time what is in it")
    }

    pub(super) fn pages(&self, window: HWND) -> Result<Rc<Pages>> {
        let title = win::describe(window).title;
        let mut known = self.pages.borrow_mut();
        if let Some((of, titled, since, pages)) = known.as_ref()
            && *of == window.0 as isize
            && *titled == title
            && since.elapsed() < KNOWN_FOR
        {
            return Ok(Rc::clone(pages));
        }
        let pages = Rc::new(self.read_pages(window, &title)?);
        *known = Some((window.0 as isize, title, Instant::now(), Rc::clone(&pages)));
        Ok(pages)
    }

    fn read_pages(&self, window: HWND, title: &str) -> Result<Pages> {
        let root = unsafe { self.automation.ElementFromHandle(window) }?;
        let all = Part {
            element: root.clone(),
            scope: TreeScope_Descendants,
        };
        let groups = self.pages_in(&all)?;
        let tops: Vec<Look> = groups
            .iter()
            .map(|group| Look {
                area: group[0].area,
                named: named_in(title, &group[0].name),
            })
            .collect();
        let is_shown = shown_of(&tops, |among| self.on_top(window, &groups, among));
        let mut shown = Vec::new();
        let mut behind = Vec::new();
        for (group, is_shown) in groups.into_iter().zip(is_shown) {
            match is_shown {
                true => shown.extend(group),
                false => behind.push(group[0].element.clone()),
            }
        }
        let parts = match behind.is_empty() {
            true => vec![all],
            false => self.parts_without(&root, &behind)?,
        };
        trace::event!(
            "event=pages shown={} behind={} parts={}",
            shown.len(),
            behind.len(),
            parts.len()
        );
        Ok(Pages {
            shown,
            #[cfg(test)]
            behind: behind.len(),
            parts,
        })
    }

    fn is_page(&self) -> windows::core::Result<IUIAutomationCondition> {
        let is_page = VARIANT::from(UIA_DocumentControlTypeId.0);
        unsafe {
            self.automation
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &is_page)
        }
    }

    /// The pages that are reported as visible, each with those inside it.
    fn pages_in(&self, all: &Part) -> Result<Vec<Vec<Page>>> {
        unsafe {
            let visible = self
                .automation
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let condition = self
                .automation
                .CreateAndCondition(&self.is_page()?, &visible)?;
            let request = self.automation.CreateCacheRequest()?;
            for property in [
                UIA_NamePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_ValueValuePropertyId,
            ] {
                request.AddProperty(property)?;
            }
            let found = all_in(all, &condition, &request)?;
            let walker = self.automation.CreateTreeWalker(&self.is_page()?)?;
            let mut groups: Vec<Vec<Page>> = Vec::new();
            let mut tops = HashMap::new();
            for element in &found {
                // Those around it were found before it.
                let outer = std::iter::successors(walker.GetParentElement(element).ok(), |page| {
                    walker.GetParentElement(page).ok()
                })
                .take(if found.len() > 1 { MOST_LAYERS } else { 0 })
                .find_map(|page| tops.get(&mark(&page)).copied());
                let at = outer.unwrap_or(groups.len());
                tops.insert(mark(element), at);
                match outer {
                    Some(at) => groups[at].push(Page::read(element)),
                    None => groups.push(vec![Page::read(element)]),
                }
            }
            Ok(groups)
        }
    }

    /// Goes down only where one of the pages behind lies, and takes all the rest
    /// in whole pieces: such a page can hold more than everything that is shown.
    fn parts_without(
        &self,
        root: &IUIAutomationElement,
        behind: &[IUIAutomationElement],
    ) -> Result<Vec<Part>> {
        let hidden: HashSet<u64> = behind.iter().map(mark).collect();
        let top = mark(root);
        let mut around = HashSet::from([top]);
        unsafe {
            let walker = self.automation.RawViewWalker()?;
            for page in behind {
                let mut outer = walker.GetParentElement(page)?;
                while around.insert(mark(&outer)) {
                    outer = walker.GetParentElement(&outer)?;
                }
            }
            let any = self.automation.CreateTrueCondition()?;
            let request = self.automation.CreateCacheRequest()?;
            let mut parts = Vec::new();
            let mut open = vec![root.clone()];
            while let Some(element) = open.pop() {
                let own = mark(&element);
                if hidden.contains(&own) {
                    continue;
                }
                let scope = match around.contains(&own) {
                    true => TreeScope_Element,
                    false => TreeScope_Subtree,
                };
                if scope == TreeScope_Element {
                    let inner = Part {
                        element: element.clone(),
                        scope: TreeScope_Children,
                    };
                    open.extend(all_in(&inner, &any, &request)?.into_iter().rev());
                }
                if own != top {
                    parts.push(Part { element, scope });
                }
            }
            Ok(parts)
        }
    }

    /// Which of these pages lies at the top in the middle of the first one, when
    /// nothing else covers the window there.
    fn on_top(&self, window: HWND, groups: &[Vec<Page>], among: &[usize]) -> Option<usize> {
        let first = among.first().map(|&at| groups[at][0].area)?;
        let common = among
            .iter()
            .fold(first, |common, &at| common.clipped_to(groups[at][0].area));
        let (x, y) = common.center();
        if common.is_empty() || win::at((x, y))?.handle_raw() != window.0 as isize {
            return None;
        }
        unsafe {
            let walker = self
                .automation
                .CreateTreeWalker(&self.is_page().ok()?)
                .ok()?;
            let hit = self.automation.ElementFromPoint(POINT { x, y }).ok()?;
            let is_same = |a: &IUIAutomationElement, b: &IUIAutomationElement| {
                self.automation
                    .CompareElements(a, b)
                    .is_ok_and(|same| same.as_bool())
            };
            let around = std::iter::successors(walker.NormalizeElement(&hit).ok(), |page| {
                walker.GetParentElement(page).ok()
            });
            around.take(MOST_LAYERS).find_map(|page| {
                among
                    .iter()
                    .copied()
                    .find(|&at| is_same(&groups[at][0].element, &page))
            })
        }
    }
}

#[cfg(test)]
impl super::Eyes {
    /// How many pages the window shows, how many lie behind them, and whether the
    /// title names one of those that are shown.
    pub(in crate::overlay::computer_control) fn count_pages(
        &self,
        window: &win::Window,
    ) -> (usize, usize, bool) {
        let pages = self.reader.pages(window.handle()).unwrap();
        let is_named = |page: &Page| named_in(&window.title, &page.name) > 0;
        (
            pages.shown.len(),
            pages.behind,
            pages.shown.iter().any(is_named),
        )
    }
}

impl Page {
    fn read(element: &IUIAutomationElement) -> Self {
        let area = unsafe { element.CachedBoundingRectangle() };
        Self {
            element: element.clone(),
            area: area.map(Area::from_rect).unwrap_or_default(),
            value: cached::text(element, UIA_ValueValuePropertyId),
            name: cached::text(element, UIA_NamePropertyId).unwrap_or_default(),
        }
    }
}

/// What tells whether a page is the one in front.
#[derive(Clone, Copy)]
struct Look {
    area: Area,
    /// How much of its name the title of the window has.
    named: usize,
}

/// For each page, whether the window shows it. Of those in the same place, that is
/// the one that the window is named after, else the one that `on_top` finds, else
/// the largest.
fn shown_of(tops: &[Look], on_top: impl Fn(&[usize]) -> Option<usize>) -> Vec<bool> {
    let size = |at: usize| i64::from(tops[at].area.width) * i64::from(tops[at].area.height);
    let mut order: Vec<usize> = (0..tops.len()).collect();
    order.sort_by_key(|&at| std::cmp::Reverse((tops[at].named, size(at))));
    let mut shown = vec![true; tops.len()];
    let mut settled: Vec<usize> = Vec::new();
    for &at in &order {
        if !shown[at] || settled.contains(&at) {
            continue;
        }
        let rivals: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&other| shown[other] && !settled.contains(&other))
            .filter(|&other| other == at || are_in_one_place(tops[at].area, tops[other].area))
            .collect();
        let equal: Vec<usize> = rivals
            .iter()
            .copied()
            .filter(|&other| tops[other].named == tops[at].named)
            .collect();
        let winner = match equal.len() {
            1 => at,
            _ => on_top(&equal).unwrap_or(at),
        };
        for other in rivals {
            shown[other] = other == winner;
        }
        settled.push(winner);
    }
    shown
}

fn are_in_one_place(one: Area, other: Area) -> bool {
    let size = |area: Area| f64::from(area.width) * f64::from(area.height);
    let smaller = size(one).min(size(other));
    smaller > 0.0 && size(one.clipped_to(other)) >= smaller * SAME_PLACE_FROM
}

fn named_in(title: &str, name: &str) -> usize {
    let name: String = plain(name).chars().take(TELLING_CHARS).collect();
    match !name.is_empty() && plain(title).contains(name.trim_end()) {
        true => name.chars().count(),
        false => 0,
    }
}

fn all_in(
    part: &Part,
    condition: &IUIAutomationCondition,
    request: &IUIAutomationCacheRequest,
) -> windows::core::Result<Vec<IUIAutomationElement>> {
    unsafe {
        let found = part
            .element
            .FindAllBuildCache(part.scope, condition, request)?;
        Ok((0..found.Length()?)
            .filter_map(|index| found.GetElement(index).ok())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look([left, top, width, height]: [i32; 4], named: usize) -> Look {
        Look {
            area: Area {
                left,
                top,
                width,
                height,
            },
            named,
        }
    }

    const NOBODY: fn(&[usize]) -> Option<usize> = |_| None;

    #[test]
    fn the_page_that_the_window_is_named_after_hides_the_others_in_its_place() {
        // One behind keeps an old place that can be larger, or higher up.
        let tops = [look([0, 0, 2000, 900], 0), look([0, 100, 2000, 900], 8)];
        assert_eq!(shown_of(&tops, NOBODY), [false, true]);
        let tops = [
            look([0, 100, 2000, 900], 4),
            look([0, 100, 2000, 900], 9),
            look([0, 100, 2000, 900], 0),
        ];
        assert_eq!(shown_of(&tops, NOBODY), [false, true, false]);
    }

    #[test]
    fn pages_side_by_side_are_all_shown() {
        let tops = [
            look([0, 100, 1000, 900], 8),
            look([1000, 100, 1000, 900], 0),
            look([0, 0, 0, 0], 0),
        ];
        assert_eq!(shown_of(&tops, NOBODY), [true, true, true]);
        // One behind them is behind both.
        let tops = [tops[0], tops[1], look([0, 100, 2000, 900], 0)];
        assert_eq!(shown_of(&tops, NOBODY), [true, true, false]);
    }

    #[test]
    fn what_lies_on_top_decides_between_two_of_the_same_name() {
        let tops = [look([0, 100, 2000, 900], 5), look([0, 100, 2000, 800], 5)];
        assert_eq!(shown_of(&tops, |_| Some(1)), [false, true]);
        assert_eq!(shown_of(&tops, NOBODY), [true, false]);
    }

    #[test]
    fn a_window_is_named_after_a_page_whatever_stands_around_it() {
        assert!(named_in("(3) Roses / Forum - Browser", "Roses / Forum") > 0);
        assert_eq!(named_in("Roses - Browser", "Lamps"), 0);
        assert_eq!(named_in("Roses - Browser", ""), 0);
        let long = "a long name ".repeat(20);
        assert!(named_in(&long.chars().take(200).collect::<String>(), &long) > 0);
    }
}
