//! Zero-extension structured reading of foreground documents, browser pages,
//! URLs and visible links via Windows UI Automation.

mod document;
mod listing;
mod selection;
mod text;
mod whole;

use std::collections::HashSet;
use std::time::Instant;

use serde_json::{Value, json};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::core::BSTR;

pub(in crate::overlay::computer_control) use listing::{ControlSummary, Snapshot, is_same_name};
pub(super) use listing::{drop_occluded_duplicate_fields, listed, notes, short_to, snapshot};
pub(super) use selection::{can_own, owns};
pub(in crate::overlay::computer_control) use whole::{PageText, text_in_front};

use super::{Area, Eyes, Screen, plain, windows as win};
use crate::overlay::computer_control::trace;
use document::{Covers, Reading};
use text::{
    clean_text, collapse_inline, filter_by_query, looks_like_browser_address, looks_like_url,
    truncate_chars,
};

const MAX_TEXT_CHARS: usize = 8_000;
/// One part of a long text. The record keeps the latest answer up to a bit more.
const PART_CHARS: usize = 15_000;
const SPARSE_DOC_CHARS: usize = 600;
const MAX_TEXT_NODES: i32 = 800;
const MAX_LINK_NODES: i32 = 800;
const MAX_LINKS: usize = 50;
const MAX_URL_NOTE_CHARS: usize = 160;
const MAX_URL_READ_CHARS: usize = 512;
const MAX_HREF_CHARS: usize = 160;
const MAX_LINK_TEXT_CHARS: usize = 120;

/// What to read of the page in front.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::overlay::computer_control) struct Passage {
    /// Only what stands around these words.
    pub query: Option<String>,
    /// The character to go on from in a long text.
    pub from: usize,
}

struct DocMatch {
    element: IUIAutomationElement,
    area: Area,
    url: Option<String>,
}

struct LinkItem {
    text: String,
    x: i32,
    y: i32,
    href: Option<String>,
}

impl Eyes {
    /// Current document URL of the foreground window (or its owning main window
    /// behind a small foreground popup), when exposed by UIA.
    pub(super) fn front_url(&self) -> Option<String> {
        for window in win::front_group() {
            if let Some(doc) = primary_document(&self.reader.automation, window.handle())
                && let Some(url) = doc.url.or_else(|| {
                    address_bar_url(&self.reader.automation, window.handle(), window.area)
                })
            {
                return Some(truncate_chars(&url, MAX_URL_NOTE_CHARS).0);
            }
        }
        None
    }

    /// Read structured text, current URL and visible links from the foreground
    /// document or window without clicking, scrolling or requiring a browser
    /// extension. When a small popup of the same app has focus, reads the
    /// owning main document window behind it if the popup itself has no document.
    pub(in crate::overlay::computer_control) fn read_page(&self, passage: &Passage) -> Value {
        let started = Instant::now();
        let group = win::front_group();
        let Some(first) = group.first() else {
            return json!({
                "status": "problem",
                "problem": "no foreground window is available to read"
            });
        };
        let screen = Screen::in_use().ok();
        let automation = &self.reader.automation;
        let (window, doc) = group
            .iter()
            .find_map(|w| primary_document(automation, w.handle()).map(|d| (w, Some(d))))
            .unwrap_or((first, None));
        let url = doc
            .as_ref()
            .and_then(|d| d.url.clone())
            .or_else(|| {
                doc.as_ref()
                    .and_then(|_| address_bar_url(automation, window.handle(), window.area))
            })
            .map(|u| truncate_chars(&u, MAX_URL_READ_CHARS).0);

        if passage.from > 0 {
            return part_from(doc.as_ref(), passage.from);
        }
        let query = passage.query.as_deref();
        let reading = extract_text(self, automation, window, doc.as_ref(), query);
        let filtered = match query {
            Some(query) if !reading.is_excerpt => filter_by_query(&reading.text, query),
            _ => reading.text,
        };
        let is_in_vain = filtered.is_empty();
        let (text, is_cut) = truncate_chars(&filtered, MAX_TEXT_CHARS);
        let truncated = is_cut || reading.covers == Covers::Beginning;
        let source = reading.source;

        let links = screen
            .map(|s| visible_links(automation, window.handle(), s, query))
            .unwrap_or_default();

        trace::event!(
            "event=page_read source={source} chars={} links={} has_url={} query={} truncated={} duration_ms={}",
            text.chars().count(),
            links.len(),
            url.is_some(),
            query.is_some(),
            truncated,
            started.elapsed().as_millis()
        );

        let mut body = json!({
            "status": "done",
            "window": window.title,
            "text": text,
            "truncated": truncated,
        });
        if let Some(limit) = reading.covers.limit() {
            body["note"] = limit.into();
        }
        if let Some(query) = query.filter(|_| is_in_vain) {
            body["found"] = format!(
                "nothing: {query:?} is not written anywhere in what was read. That says nothing \
                 about what else is there; read without a query"
            )
            .into();
        }
        if let Some(url) = url {
            body["url"] = url.into();
        }
        if !links.is_empty() {
            let items: Vec<Value> = links
                .into_iter()
                .map(|link| {
                    let mut entry = json!({
                        "text": link.text,
                        "x": link.x,
                        "y": link.y,
                    });
                    if let Some(href) = link.href {
                        entry["href"] = href.into();
                    }
                    entry
                })
                .collect();
            body["links"] = Value::from(items);
        }
        body
    }
}

/// The next part of a text that is too long for one answer.
fn part_from(doc: Option<&DocMatch>, from: usize) -> Value {
    let pattern =
        doc.and_then(|doc| unsafe { doc.element.GetCurrentPatternAs(UIA_TextPatternId) }.ok());
    let part = pattern
        .and_then(|pattern| whole::all_text(&pattern))
        .map(|all| PageText::cut(&all, from, PART_CHARS))
        .filter(|part| !part.is_empty());
    match part {
        Some(part) => json!({ "status": "done", "text": part.told(PART_CHARS) }),
        None => json!({
            "status": "problem",
            "problem": "the text in front does not go that far"
        }),
    }
}

fn primary_document(automation: &IUIAutomation, hwnd: HWND) -> Option<DocMatch> {
    unsafe {
        let root = automation.ElementFromHandle(hwnd).ok()?;
        let is_doc = automation
            .CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_DocumentControlTypeId.0),
            )
            .ok()?;
        let visible = automation
            .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))
            .ok()?;
        let cond = automation.CreateAndCondition(&is_doc, &visible).ok()?;
        let cache = automation.CreateCacheRequest().ok()?;
        cache.AddProperty(UIA_BoundingRectanglePropertyId).ok()?;
        cache.AddProperty(UIA_ValueValuePropertyId).ok()?;
        let found = root
            .FindAllBuildCache(TreeScope_Descendants, &cond, &cache)
            .ok()?;
        let mut best: Option<DocMatch> = None;
        for index in 0..found.Length().ok()?.min(32) {
            let Ok(element) = found.GetElement(index) else {
                continue;
            };
            let Ok(rect) = element.CachedBoundingRectangle() else {
                continue;
            };
            let area = Area::from_rect(rect);
            if area.is_empty() {
                continue;
            }
            let url = cached_string(&element, UIA_ValueValuePropertyId)
                .filter(|value| looks_like_url(value));
            let score = i64::from(area.width) * i64::from(area.height);
            let better = match &best {
                None => true,
                Some(prev) => {
                    let prev_score = i64::from(prev.area.width) * i64::from(prev.area.height);
                    (url.is_some() && prev.url.is_none() && score * 4 >= prev_score)
                        || score > prev_score
                }
            };
            if better {
                best = Some(DocMatch { element, area, url });
            }
        }
        best
    }
}

/// Fallback for browsers whose Document element omits `ValuePattern`: inspect
/// top-strip edit controls for a URL-shaped value without relying on localized
/// control names.
fn address_bar_url(automation: &IUIAutomation, hwnd: HWND, win_area: Area) -> Option<String> {
    if win_area.is_empty() {
        return None;
    }
    let max_top = win_area.top + (win_area.height / 4).max(160);
    unsafe {
        let root = automation.ElementFromHandle(hwnd).ok()?;
        let is_edit = automation
            .CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_EditControlTypeId.0),
            )
            .ok()?;
        let visible = automation
            .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))
            .ok()?;
        let cond = automation.CreateAndCondition(&is_edit, &visible).ok()?;
        let cache = automation.CreateCacheRequest().ok()?;
        cache.AddProperty(UIA_BoundingRectanglePropertyId).ok()?;
        cache.AddProperty(UIA_ValueValuePropertyId).ok()?;
        cache
            .SetAutomationElementMode(AutomationElementMode_None)
            .ok()?;
        let found = root
            .FindAllBuildCache(TreeScope_Descendants, &cond, &cache)
            .ok()?;
        let mut best: Option<(i32, String)> = None;
        for index in 0..found.Length().ok()?.min(32) {
            let Ok(element) = found.GetElement(index) else {
                continue;
            };
            let Ok(rect) = element.CachedBoundingRectangle() else {
                continue;
            };
            let area = Area::from_rect(rect);
            if area.is_empty() || area.top > max_top {
                continue;
            }
            let Some(value) = cached_string(&element, UIA_ValueValuePropertyId) else {
                continue;
            };
            if !looks_like_browser_address(&value) {
                continue;
            }
            if best.as_ref().is_none_or(|(top, _)| area.top < *top) {
                best = Some((area.top, value));
            }
        }
        best.map(|(_, url)| url)
    }
}

fn extract_text(
    eyes: &Eyes,
    automation: &IUIAutomation,
    window: &win::Window,
    doc: Option<&DocMatch>,
    query: Option<&str>,
) -> Reading {
    let from_document = doc.and_then(|doc| document::read(&doc.element, query));
    let is_enough =
        |reading: &Reading| reading.is_excerpt || reading.text.chars().count() >= SPARSE_DOC_CHARS;
    if let Some(reading) = from_document.as_ref().filter(|reading| is_enough(reading)) {
        return reading.clone();
    }
    let from_tree = Reading::visible(text_from_tree(automation, window.handle()), "accessibility");
    let longest = from_document
        .into_iter()
        .chain([from_tree])
        .rev()
        .max_by_key(|reading| reading.text.chars().count())
        .filter(|reading| !reading.text.is_empty());
    longest.unwrap_or_else(|| {
        let mut labels = eyes.written();
        labels.sort_by_key(|spot| (spot.area.top / 16, spot.area.left));
        let lines: Vec<String> = labels.into_iter().map(|spot| spot.name).collect();
        let text = clean_text(&lines.join("\n"));
        let source = if text.is_empty() { "empty" } else { "ocr" };
        Reading::visible(text, source)
    })
}

fn text_from_tree(automation: &IUIAutomation, hwnd: HWND) -> String {
    let kinds = [
        UIA_TextControlTypeId,
        UIA_HyperlinkControlTypeId,
        UIA_ListItemControlTypeId,
        UIA_TreeItemControlTypeId,
        UIA_DataItemControlTypeId,
    ];
    let items: Option<Vec<(i32, i32, String)>> = unsafe {
        let root = automation.ElementFromHandle(hwnd).ok();
        let root = match root {
            Some(r) => r,
            None => return String::new(),
        };
        let conds = kinds
            .iter()
            .map(|kind| {
                automation
                    .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
                    .map(Some)
            })
            .collect::<windows::core::Result<Vec<_>>>()
            .ok();
        let Some(conds) = conds else {
            return String::new();
        };
        let Ok(any_kind) = automation.CreateOrConditionFromNativeArray(&conds) else {
            return String::new();
        };
        let Ok(visible) =
            automation.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))
        else {
            return String::new();
        };
        let Ok(cond) = automation.CreateAndCondition(&any_kind, &visible) else {
            return String::new();
        };
        let Ok(cache) = automation.CreateCacheRequest() else {
            return String::new();
        };
        let _ = cache.AddProperty(UIA_NamePropertyId);
        let _ = cache.AddProperty(UIA_BoundingRectanglePropertyId);
        let _ = cache.SetAutomationElementMode(AutomationElementMode_None);
        let Ok(found) = root.FindAllBuildCache(TreeScope_Descendants, &cond, &cache) else {
            return String::new();
        };
        let count = found.Length().unwrap_or(0).min(MAX_TEXT_NODES);
        let mut rows = Vec::new();
        for index in 0..count {
            let Ok(element) = found.GetElement(index) else {
                continue;
            };
            let Ok(rect) = element.CachedBoundingRectangle() else {
                continue;
            };
            let area = Area::from_rect(rect);
            if area.is_empty() {
                continue;
            }
            if let Some(name) = cached_string(&element, UIA_NamePropertyId) {
                rows.push((area.top, area.left, name));
            }
        }
        Some(rows)
    };
    let mut rows = items.unwrap_or_default();
    rows.sort_by_key(|(top, left, _)| (*top / 16, *left));
    let raw: String = rows
        .into_iter()
        .map(|(_, _, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    clean_text(&raw)
}

fn visible_links(
    automation: &IUIAutomation,
    hwnd: HWND,
    screen: Screen,
    query: Option<&str>,
) -> Vec<LinkItem> {
    let needle = query.map(plain);
    let mut raw: Vec<(i32, i32, LinkItem)> = Vec::new();
    unsafe {
        let Ok(root) = automation.ElementFromHandle(hwnd) else {
            return Vec::new();
        };
        let Ok(is_link) = automation.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_HyperlinkControlTypeId.0),
        ) else {
            return Vec::new();
        };
        let Ok(visible) =
            automation.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))
        else {
            return Vec::new();
        };
        let Ok(cond) = automation.CreateAndCondition(&is_link, &visible) else {
            return Vec::new();
        };
        let Ok(cache) = automation.CreateCacheRequest() else {
            return Vec::new();
        };
        let _ = cache.AddProperty(UIA_NamePropertyId);
        let _ = cache.AddProperty(UIA_ValueValuePropertyId);
        let _ = cache.AddProperty(UIA_BoundingRectanglePropertyId);
        let _ = cache.SetAutomationElementMode(AutomationElementMode_None);
        let Ok(found) = root.FindAllBuildCache(TreeScope_Descendants, &cond, &cache) else {
            return Vec::new();
        };
        let count = found.Length().unwrap_or(0).min(MAX_LINK_NODES);
        for index in 0..count {
            let Ok(element) = found.GetElement(index) else {
                continue;
            };
            let Ok(rect) = element.CachedBoundingRectangle() else {
                continue;
            };
            let area = Area::from_rect(rect).clipped_to(screen.area);
            if area.is_empty() {
                continue;
            }
            let Some(name) = cached_string(&element, UIA_NamePropertyId) else {
                continue;
            };
            let href = cached_string(&element, UIA_ValueValuePropertyId)
                .filter(|value| looks_like_url(value))
                .map(|value| truncate_chars(&value, MAX_HREF_CHARS).0);
            if let Some(needle) = &needle {
                let matches_name = plain(&name).contains(needle);
                let matches_href = href.as_deref().is_some_and(|h| plain(h).contains(needle));
                if !matches_name && !matches_href {
                    continue;
                }
            }
            let (x, y) = screen.to_model(area.center());
            let (text, _) = truncate_chars(&name, MAX_LINK_TEXT_CHARS);
            raw.push((area.top, area.left, LinkItem { text, x, y, href }));
        }
    }
    raw.sort_by_key(|(top, left, _)| (*top / 16, *left));
    let mut seen = HashSet::new();
    raw.into_iter()
        .map(|(_, _, item)| item)
        .filter(|item| seen.insert((plain(&item.text), item.x / 10, item.y / 10)))
        .take(MAX_LINKS)
        .collect()
}

unsafe fn cached_string(
    element: &IUIAutomationElement,
    property: UIA_PROPERTY_ID,
) -> Option<String> {
    let value = unsafe { element.GetCachedPropertyValueEx(property, true) }.ok()?;
    let text = BSTR::try_from(&value).ok()?.to_string();
    let cleaned = collapse_inline(&text);
    (!cleaned.is_empty()).then_some(cleaned)
}
