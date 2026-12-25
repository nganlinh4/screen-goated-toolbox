//! Opening programs, pages, folders and documents.

use std::time::{Duration, Instant};

use super::super::open;
use super::focus::owned_tab_count;
use super::{LOOK_AGAIN, Run, Trouble, input, window_title};
use crate::overlay::computer_control::diary;
use crate::overlay::computer_control::eyes::{Patience, Window, front, likeness, plain, titled};
use crate::overlay::computer_control::hands::browser::is_browser;
use crate::overlay::computer_control::hands::keys::parse_key_sequence;

/// Big programs take ten seconds, and what follows is typed into them.
const OPENS_WITHIN: Duration = Duration::from_secs(20);
/// It was in front already, and may have nothing new to show.
const SHOWS_WITHIN: Duration = Duration::from_secs(3);
const SPLASH_STAYS: Duration = Duration::from_secs(8);
/// By then a window that opened behind the others stays there.
const COMES_BY_ITSELF: Duration = Duration::from_millis(1200);
const TAB_OPENS_WITHIN: Duration = Duration::from_millis(1500);

impl Run<'_> {
    pub(super) fn open(
        &mut self,
        what: &str,
        also: Option<&str>,
    ) -> Result<Option<String>, Trouble> {
        let before = window_title();
        let others = titled();
        let found = open::find(what)
            .or_else(|error| match also {
                Some(also) if also != what => open::find(also).map_err(|_| error),
                _ => Err(error),
            })
            .map_err(|error| Trouble::Problem("open_lookup_failed", format!("{error:#}")))?;
        let opened = found.title.clone();
        let empty_tab = match found.page() {
            Some(address) => self.open_in_new_tab(address)?,
            None => None,
        };
        let is_with_app = match self.app {
            Some(app) if empty_tab.is_none() => open::open_with(&found, app)
                .map_err(|error| Trouble::Problem("open_with_failed", format!("{error:#}")))?,
            _ => false,
        };
        if empty_tab.is_none() && !is_with_app {
            open::open(&found)
                .map_err(|error| Trouble::Problem("launch_failed", format!("{error:#}")))?;
        }
        let names: Vec<String> = [Some(opened.as_str()), self.app.filter(|_| is_with_app)]
            .into_iter()
            .flatten()
            .map(plain)
            .collect();
        let was_there = likeness(&plain(&opened), &plain(&before)) > 0.0;
        let longest = if was_there {
            SHOWS_WITHIN
        } else {
            OPENS_WITHIN
        };
        let since = empty_tab.as_ref().unwrap_or(&before);
        let came = self.wait_until(longest, |waited| {
            if waited >= COMES_BY_ITSELF {
                fetch_from_behind(&names, &others);
            }
            window_title() != *since
        })?;
        if !came && !was_there {
            return Err(Trouble::Problem(
                "open_timeout",
                format!(
                    "{opened:?} was started, but none of its windows came to the front within {} \
                 seconds; {before:?} is still there",
                    OPENS_WITHIN.as_secs()
                ),
            ));
        }
        // Some programs have no other window than one that looks like a splash.
        self.wait_until(SPLASH_STAYS, |_| !front().is_some_and(|it| it.is_splash()))?;
        self.arrive(Patience::OPENED)?;
        let title = window_title();
        Ok(Some(if title == before {
            format!("opened {opened:?}, but no new window came to the front")
        } else {
            format!("opened {opened:?}; {title:?} is in front")
        }))
    }

    /// Use the browser in front, if there is one that has tabs. Returns the
    /// title of the empty tab the page is on its way to.
    fn open_in_new_tab(&self, address: &str) -> Result<Option<String>, Trouble> {
        if !front().is_some_and(|window| is_browser(&window)) {
            return Ok(None);
        }
        let before = window_title();
        let tabs_before = self.tabs_in_front();
        input::press_chords(&parse_key_sequence("ctrl+t")?, self.reins())?;
        // A window without tabs ignores the keys, and what has the focus there
        // is not an address field. The title says nothing beside an empty tab.
        let has_opened = self.wait_until(TAB_OPENS_WITHIN, |_| {
            window_title() != before
                || tabs_before.is_some_and(|count| self.tabs_in_front() > Some(count))
        })?;
        if !has_opened {
            return Ok(None);
        }
        if !self.wait_until(TAB_OPENS_WITHIN, |_| self.is_at_an_empty_field())? {
            return Ok(None);
        }
        let empty_tab = window_title();
        input::type_text(address, self.reins())?;
        // What the browser completes behind the cursor is not wanted.
        input::press_chords(&parse_key_sequence("delete,enter")?, self.reins())?;
        Ok(Some(empty_tab))
    }

    fn is_at_an_empty_field(&self) -> bool {
        self.eyes.focused().is_some_and(|focus| {
            focus.control.kind == "text field" && focus.text.is_none_or(|text| text.is_empty())
        })
    }

    fn tabs_in_front(&self) -> Option<usize> {
        owned_tab_count(self.eyes, &front()?)
    }

    /// Returns whether it became true in time. `is_true` gets the time waited.
    fn wait_until(
        &self,
        longest: Duration,
        is_true: impl Fn(Duration) -> bool,
    ) -> Result<bool, Trouble> {
        let started = Instant::now();
        while !is_true(started.elapsed()) {
            if started.elapsed() >= longest {
                return Ok(false);
            }
            self.reins().pause(LOOK_AGAIN)?;
        }
        Ok(true)
    }
}

/// Windows may keep a new window behind the one in use.
fn fetch_from_behind(names: &[String], others: &[Window]) {
    let is_new = |window: &Window| !others.iter().any(|other| other.is_same(window));
    let is_it = |window: &Window| {
        let title = plain(&window.title);
        names.iter().any(|name| likeness(name, &title) > 0.0)
    };
    if let Some(window) = titled()
        .iter()
        .find(|window| is_new(window) && is_it(window))
    {
        let came = window.bring_to_front();
        diary::note("  fetched", || format!("{came} {:?}", window.title));
    }
}
