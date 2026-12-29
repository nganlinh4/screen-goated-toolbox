//! Activate existing contexts without opening or invoking content.

use std::time::{Duration, Instant};

use super::{Patience, Run, Trouble, Window, input};
use crate::overlay::computer_control::eyes::{Eyes, Tab, front, plain, strip_tab_status, titled};
use crate::overlay::computer_control::hands::keys::parse_key_sequence;
use crate::overlay::computer_control::hands::reins::Reins;
use crate::win_raii::lock_unpoisoned;
use sgt_control_core::hands_shared::matches_title;
use sgt_control_core::judge::{Evidence, Judge};
use sgt_control_core::types::WindowSummary;

const SEARCH_LIMIT: Duration = Duration::from_secs(4);
const SELECTION_LIMIT: Duration = Duration::from_secs(1);
const RESOLVE_WITHIN: Duration = Duration::from_millis(1500);
const RESOLVE_FROM: f64 = 0.80;

fn unresolved(reason: &'static str) -> Trouble {
    let what = match reason {
        "multiple_targets" => {
            "Several targets match. Use the listed window reference and a specific tab title if applicable."
        }
        "missing_target" => {
            "No matching existing window or tab was found. Check the listed window and tab titles and try another approach."
        }
        "stale_target" => {
            "This window reference is missing or its identity or title changed. Inspect the current windows."
        }
        "focus_denied" => "The requested window could not be brought forward.",
        "incomplete_inventory" => "The open targets could not all be checked.",
        _ => "The original target or its selection could not be verified.",
    };
    Trouble::Problem(reason, what.into())
}

fn exact_tab_title(name: &str, wanted: &str) -> bool {
    let clean_wanted = plain(strip_tab_status(wanted));
    !clean_wanted.is_empty() && plain(strip_tab_status(name)) == clean_wanted
}

/// Browsers write their own remarks behind a title, in the user's language.
fn begins_with_tab_title(name: &str, wanted: &str) -> bool {
    name.match_indices(" - ")
        .any(|(end, _)| exact_tab_title(&name[..end], wanted))
}

fn unique<T>(mut matches: Vec<T>) -> Result<T, Trouble> {
    match matches.len() {
        0 => Err(unresolved("missing_target")),
        1 => Ok(matches.remove(0)),
        _ => Err(unresolved("multiple_targets")),
    }
}

fn owners(judge: &Judge, windows: Vec<Window>, title: Option<&str>) -> Vec<Window> {
    let Some(title) = title else { return windows };
    let mut found: Vec<_> = windows
        .iter()
        .filter(|window| matches_title(&window.title, title))
        .cloned()
        .collect();
    if found.iter().any(|w| w.title.eq_ignore_ascii_case(title)) {
        found.retain(|w| w.title.eq_ignore_ascii_case(title));
    }
    if !found.is_empty() || windows.is_empty() {
        return found;
    }
    let names: Vec<String> = windows.iter().take(40).map(|w| w.title.clone()).collect();
    let evidence = Evidence::default().text(&format!("Requested window: {title:?}"));
    if let Ok(Some((at, conf))) = judge.choose(
        evidence,
        "Which open window matches the requested title?",
        &names,
        "None of these windows matches",
        RESOLVE_WITHIN,
    ) && conf >= RESOLVE_FROM
    {
        return windows
            .iter()
            .filter(|w| w.title == windows[at].title)
            .cloned()
            .collect();
    }
    Vec::new()
}

fn find_tabs(
    judge: &Judge,
    eyes: &Eyes,
    windows: Vec<Window>,
    wanted: &str,
    reins: &Reins,
) -> Result<Vec<(Window, Tab)>, Trouble> {
    let started = Instant::now();
    let mut found = Vec::new();
    let mut all_tabs = Vec::new();
    let mut unreadable = 0;
    let count = windows.len();
    for window in windows {
        reins.pause(Duration::ZERO)?;
        if started.elapsed() >= SEARCH_LIMIT {
            return Err(unresolved("incomplete_inventory"));
        }
        if window.is_out_of_reach() {
            continue;
        }
        let Ok(tabs) = eyes.tabs(&window) else {
            unreadable += 1;
            continue;
        };
        for tab in tabs {
            if !eyes.owns_tab(&window, &tab) {
                continue;
            }
            if matches_title(&tab.name, wanted) {
                found.push((window.clone(), tab));
            } else {
                all_tabs.push((window.clone(), tab));
            }
        }
    }
    for is_meant in [exact_tab_title, begins_with_tab_title] {
        if found.iter().any(|(_, tab)| is_meant(&tab.name, wanted)) {
            found.retain(|(_, tab)| is_meant(&tab.name, wanted));
            break;
        }
    }
    sgt_control_core::trace_event!(
        "event=focus_search windows={count} matches={} unreadable={unreadable} duration_ms={}",
        found.len(),
        started.elapsed().as_millis()
    );
    if unreadable != 0 {
        return Err(unresolved("incomplete_inventory"));
    }
    if found.is_empty() && !all_tabs.is_empty() {
        let names: Vec<String> = all_tabs
            .iter()
            .take(40)
            .map(|(_, tab)| tab.name.clone())
            .collect();
        let evidence = Evidence::default().text(&format!("Requested tab: {wanted:?}"));
        if let Ok(Some((at, conf))) = judge.choose(
            evidence,
            "Which open tab matches the requested tab title?",
            &names,
            "None of these tabs matches",
            RESOLVE_WITHIN,
        ) && conf >= RESOLVE_FROM
        {
            found.push(all_tabs.remove(at));
        }
    }
    Ok(found)
}

fn find_tab(
    judge: &Judge,
    eyes: &Eyes,
    windows: Vec<Window>,
    wanted: &str,
    reins: &Reins,
) -> Result<(Window, Tab), Trouble> {
    unique(find_tabs(judge, eyes, windows, wanted, reins)?)
}

/// Pick one tab to close from matching candidates. Multiple matches with
/// distinct titles are ambiguous; exact duplicate titles close one duplicate
/// (preferring an unselected duplicate so active work stays undisturbed).
fn pick_tab_to_close<T>(mut matches: Vec<(String, bool, T)>) -> Result<(T, usize), Trouble> {
    match matches.len() {
        0 => Err(unresolved("missing_target")),
        1 => Ok((matches.remove(0).2, 0)),
        count => {
            let first = plain(strip_tab_status(&matches[0].0));
            if matches
                .iter()
                .any(|(title, _, _)| plain(strip_tab_status(title)) != first)
            {
                return Err(unresolved("multiple_targets"));
            }
            let index = matches
                .iter()
                .rposition(|(_, selected, _)| !*selected)
                .unwrap_or(count - 1);
            Ok((matches.remove(index).2, count - 1))
        }
    }
}

pub(super) fn owned_tab_count(eyes: &Eyes, window: &Window) -> Option<usize> {
    let tabs = eyes.tabs(window).ok()?;
    Some(tabs.iter().filter(|tab| eyes.owns_tab(window, tab)).count())
}

fn active_tab_in(eyes: &Eyes, window: &Window) -> Option<Tab> {
    eyes.tabs(window)
        .ok()?
        .into_iter()
        .find(|tab| eyes.owns_tab(window, tab) && tab.selected().unwrap_or(false))
}

fn activate(window: &Window, check_title: bool, reins: &Reins) -> Result<(), Trouble> {
    reins.pause(Duration::ZERO)?;
    if window.is_gone() || (check_title && !window.has_kept_its_title()) || window.is_out_of_reach()
    {
        return Err(unresolved("target_changed"));
    }
    #[cfg(test)]
    crate::overlay::computer_control::hands::fence::check_window(window)?;
    if !window.is_in_front() && !window.bring_to_front() {
        return Err(unresolved("focus_denied"));
    }
    reins.check()?;
    if !window.is_in_front() {
        return Err(unresolved("focus_denied"));
    }
    Ok(())
}

fn select(eyes: &Eyes, window: &Window, tab: &Tab, reins: &Reins) -> Result<(), Trouble> {
    let stale = || unresolved("target_changed");
    let selected = || tab.selected().map_err(|_| stale());
    let already = selected()?;
    if !eyes.owns_tab(window, tab) || !window.is_in_front() {
        return Err(stale());
    }
    if !already {
        reins.pause(Duration::ZERO)?;
        if !window.is_in_front() || !eyes.owns_tab(window, tab) {
            return Err(stale());
        }
        tab.select().map_err(|_| stale())?;
    }
    let started = Instant::now();
    loop {
        reins.check()?;
        if !window.is_in_front() {
            return Err(stale());
        }
        if selected()? {
            sgt_control_core::trace_event!("event=tab_selection already_selected={already}");
            return Ok(());
        }
        if started.elapsed() >= SELECTION_LIMIT {
            return Err(unresolved("selection_unverified"));
        }
        reins.pause(Duration::from_millis(25))?;
    }
}

fn matches_reference(reference: &str, shown: &[WindowSummary], current: &str, title: &str) -> bool {
    reference == current
        && shown
            .iter()
            .any(|w| w.reference.as_deref() == Some(reference) && w.title == title)
}

impl Run<'_> {
    fn window_owners(&self, title: Option<&str>, tab: bool) -> Result<Vec<Window>, Trouble> {
        let windows = titled();
        if let Some(reference) = title.map(str::trim).filter(|s| s.starts_with("@w")) {
            let shown = lock_unpoisoned(&self.worker.shown);
            let shown = shown.as_ref().ok_or_else(|| unresolved("stale_target"))?;
            let current = windows
                .into_iter()
                .find(|w| matches_reference(reference, &shown.windows, &w.reference(), &w.title))
                .ok_or_else(|| unresolved("stale_target"))?;
            return Ok(vec![current]);
        }
        let found = owners(&self.worker.judge, windows, title);
        if !found.is_empty() || !tab {
            return Ok(found);
        }
        // Within a single batch, closing a tab changes the browser window's
        // title; keep addressing the same live window handle for later steps.
        if let Some(wanted) = title
            && let Some((prev_title, prev_window)) = &self.last_tab_window
            && prev_title.eq_ignore_ascii_case(wanted)
            && !prev_window.is_gone()
        {
            return Ok(vec![prev_window.clone()]);
        }
        Ok(found)
    }

    pub(super) fn switch_to(
        &mut self,
        title: Option<&str>,
        tab: Option<&str>,
    ) -> Result<Option<String>, Trouble> {
        let windows = self.window_owners(title, tab.is_some())?;
        let (window, item) = match tab {
            Some(name) => {
                let (owner, tab) =
                    find_tab(&self.worker.judge, self.eyes, windows, name, self.reins())?;
                if let Some(wanted) = title {
                    self.last_tab_window = Some((wanted.to_string(), owner.clone()));
                }
                (owner, Some(tab))
            }
            None => (unique(windows)?, None),
        };
        activate(&window, item.is_none(), self.reins())?;
        if let Some(item) = &item {
            select(self.eyes, &window, item, self.reins())?;
        }
        self.arrive(Patience::PICTURE)?;
        self.reins().check()?;
        if !window.is_in_front() {
            return Err(unresolved("focus_denied"));
        }
        if let Some(item) = item {
            if !self.eyes.owns_tab(&window, &item) || !item.selected().unwrap_or(false) {
                return Err(unresolved("selection_unverified"));
            }
            sgt_control_core::trace_event!("event=focus_verified kind=tab");
            Ok(Some(format!(
                "Existing tab {:?} is selected in the foreground window.",
                item.name
            )))
        } else {
            sgt_control_core::trace_event!("event=focus_verified kind=window");
            Ok(Some(format!(
                "Window {:?} is in front. Only the window was verified.",
                window.title
            )))
        }
    }

    pub(super) fn close_tab(
        &mut self,
        title: Option<&str>,
        tab: Option<&str>,
    ) -> Result<Option<String>, Trouble> {
        let ((window, item), remaining) = match tab {
            Some(name) => {
                let matches = find_tabs(
                    &self.worker.judge,
                    self.eyes,
                    self.window_owners(title, true)?,
                    name,
                    self.reins(),
                )?;
                let keyed = matches
                    .into_iter()
                    .map(|(owner, item)| {
                        let selected = item.selected().unwrap_or(false);
                        let name = item.name.clone();
                        (name, selected, (owner, item))
                    })
                    .collect();
                let picked = pick_tab_to_close(keyed)?;
                if let Some(wanted) = title {
                    self.last_tab_window = Some((wanted.to_string(), (picked.0).0.clone()));
                }
                picked
            }
            None => {
                let window = match title {
                    Some(title) => unique(self.window_owners(Some(title), true)?)?,
                    None => front().ok_or_else(|| unresolved("missing_target"))?,
                };
                if window.is_out_of_reach() {
                    return Err(unresolved("focus_denied"));
                }
                let tabs = self
                    .eyes
                    .tabs(&window)
                    .map_err(|_| unresolved("incomplete_inventory"))?;
                let active: Vec<_> = tabs
                    .into_iter()
                    .filter(|item| {
                        self.eyes.owns_tab(&window, item) && item.selected().unwrap_or(false)
                    })
                    .collect();
                ((window, unique(active)?), 0)
            }
        };
        let was_active = item.selected().unwrap_or(false);
        // Remember the user's current tab before closing a background tab so
        // closing an inactive tab restores focus to what the user was viewing.
        let restore_tab = (!was_active)
            .then(|| active_tab_in(self.eyes, &window))
            .flatten();
        let before_count = owned_tab_count(self.eyes, &window);
        activate(&window, false, self.reins())?;
        select(self.eyes, &window, &item, self.reins())?;
        if !window.is_in_front()
            || !self.eyes.owns_tab(&window, &item)
            || !item.selected().unwrap_or(false)
        {
            return Err(unresolved("target_changed"));
        }
        input::press_chords(&parse_key_sequence("ctrl+w")?, self.reins())?;
        let started = Instant::now();
        let mut closed = false;
        while started.elapsed() < SELECTION_LIMIT {
            self.reins().check()?;
            if window.is_gone()
                || item.is_gone()
                || !self.eyes.owns_tab(&window, &item)
                || before_count.is_some_and(|before| {
                    owned_tab_count(self.eyes, &window).is_some_and(|now| now < before)
                })
            {
                closed = true;
                break;
            }
            if let Some(alert) = self.eyes.alert(self.screen) {
                return Err(Trouble::Problem(
                    "unexpected_dialog",
                    format!(
                        "closing tab {:?} opened a dialog: {:?}. Decide what the user would want",
                        item.name, alert.text
                    ),
                ));
            }
            self.reins().pause(Duration::from_millis(25))?;
        }
        if closed
            && let Some(prev) = restore_tab
            && !window.is_gone()
            && !prev.is_gone()
            && self.eyes.owns_tab(&window, &prev)
            && !prev.selected().unwrap_or(false)
        {
            let _ = prev.select();
            let _ = self.reins().pause(Duration::from_millis(60));
        }
        self.arrive(Patience::PICTURE)?;
        if !closed {
            return Err(Trouble::Problem(
                "close_unverified",
                format!("tab {:?} did not close", item.name),
            ));
        }
        sgt_control_core::trace_event!("event=tab_closed duplicates_remaining={remaining}");
        Ok(Some(if remaining > 0 {
            format!(
                "Closed tab {:?} ({remaining} other tab(s) with the same title remain).",
                item.name
            )
        } else {
            format!("Closed tab {:?}.", item.name)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_binds_the_shown_owner_and_title_even_with_duplicates() {
        let shown = [WindowSummary {
            title: "same".into(),
            reference: Some("@w4.7".into()),
            ..Default::default()
        }];
        assert!(matches_reference("@w4.7", &shown, "@w4.7", "same"));
        assert!(!matches_reference("@w4.7", &shown, "@w5.7", "same"));
        assert!(!matches_reference("@w4.7", &shown, "@w4.8", "same"));
        assert!(!matches_reference("@w4.7", &shown, "@w4.7", "changed"));
        assert!(!matches_reference("@w4.7", &[], "@w4.7", "same"));
    }

    #[test]
    fn duplicate_tab_titles_prefer_closing_an_inactive_copy() {
        let matches = vec![
            ("Example Page".to_string(), true, 1),
            ("Example Page".to_string(), false, 2),
        ];
        assert_eq!(pick_tab_to_close(matches).unwrap(), (2, 1));

        let both_inactive = vec![
            ("Example Page".to_string(), false, 1),
            ("Example Page".to_string(), false, 2),
        ];
        assert_eq!(pick_tab_to_close(both_inactive).unwrap(), (2, 1));
    }

    #[test]
    fn distinct_matching_tab_titles_remain_ambiguous() {
        let matches = vec![
            ("Alpha One".to_string(), false, 1),
            ("Alpha Two".to_string(), false, 2),
        ];
        assert!(matches!(
            pick_tab_to_close(matches),
            Err(Trouble::Problem("multiple_targets", _))
        ));
    }

    #[test]
    fn remarks_behind_a_tab_title_do_not_change_whose_it_is() {
        let remark = "Video Site - Inactive tab - 219 MB freed up";
        assert!(!exact_tab_title(remark, "Video Site"));
        assert!(begins_with_tab_title(remark, "Video Site"));
        assert!(begins_with_tab_title(
            "(3) Video Site - Remark",
            "Video Site"
        ));
        assert!(!begins_with_tab_title(
            "Song Title - Video Site",
            "Video Site"
        ));
    }
}
