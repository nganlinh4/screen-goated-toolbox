//! Goes back when a step opened another page than it was meant to.
//!
//! The model that chooses the steps seldom does that by itself. It takes the
//! wrong page for the present state and looks for a way on from there, which
//! once cost nine more steps and left the user's tab in disorder.

use std::time::Duration;

use anyhow::Result;
use serde_json::json;

use super::Next;
use crate::overlay::computer_control::eyes::Snapshot;
use crate::overlay::computer_control::hands::Work;
use crate::overlay::computer_control::judge::{Evidence, Judge};
use crate::overlay::computer_control::steps;
use crate::overlay::computer_control::trace;

/// How the step back is called in the record.
pub(super) const BACK: &str = "go back, because the step before opened the wrong page";
/// Someone has to find another way at some point.
const MOST_IN_A_TASK: usize = 3;
const BACK_KEYS: &str = "alt+left";
const ANSWER_WITHIN: Duration = Duration::from_secs(4);

const IS_WRONG: &str = "Did the latest step open something else than it was meant to open, so that \
    the assistant has to go back before it can go on?";
const IS_ON_THE_WAY: &str = "Is the page that is open now the one that the latest step was meant to \
    open, or a sensible step on the way to what the user wants?";
/// Provisional. On mock pages nine wrong ones had 0.63 or more for the first
/// question and 0.24 or less for the second, fifteen right ones 0.30 or less and
/// 0.77 or more. Mock pages prove nothing about real ones: measure there.
const WRONG_FROM: f64 = 0.6;
const ON_THE_WAY_BELOW: f64 = 0.3;

/// A page before and after a step.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Led {
    from: String,
    to: String,
    in_new_tab: bool,
}

/// Where the browser is.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Page {
    url: String,
    title: String,
    tabs: usize,
}

impl Page {
    pub(super) fn shown_in(snapshot: &Snapshot) -> Option<Self> {
        Some(Self {
            url: snapshot.url.clone()?,
            title: snapshot.windows.first().cloned().unwrap_or_default(),
            tabs: snapshot.tabs.len(),
        })
    }

    /// Another place on the same page is no other page.
    fn address(&self) -> &str {
        self.url.split('#').next().unwrap_or_default()
    }

    pub(super) fn led_to(&self, now: &Self) -> Option<Led> {
        let named = |page: &Self| format!("{:?} ({})", page.title, page.url);
        (self.address() != now.address()).then(|| Led {
            from: named(self),
            to: named(now),
            in_new_tab: now.tabs > self.tabs,
        })
    }
}

impl Led {
    /// For the record of the task.
    pub(super) fn told(&self) -> String {
        let place = if self.in_new_tab { " in a new tab" } else { "" };
        format!("It led from {} to {}{place}.", self.from, self.to)
    }
}

/// A step that opened a page, still to be judged.
#[derive(Clone)]
pub(super) struct Turn {
    summary: String,
    led: Led,
}

impl Turn {
    /// For a step that followed a link. A new tab leaves the page before as it
    /// was.
    pub(super) fn to_judge(summary: &str, led: &Led, backs: usize) -> Option<Self> {
        (!led.in_new_tab && backs < MOST_IN_A_TASK).then(|| Self {
            summary: summary.to_string(),
            led: led.clone(),
        })
    }

    pub(super) fn is_wrong(&self, judge: &Judge, asked: &str, picture: &[u8]) -> Result<bool> {
        let words = format!(
            "The user wants: {asked}\nThe latest step: {}\nThe page before: {}\nThe page now, in \
             the picture: {}",
            self.summary, self.led.from, self.led.to
        );
        let evidence = Evidence::default().picture(picture).text(&words);
        let [wrong, on_the_way] = judge.ask(evidence, [IS_WRONG, IS_ON_THE_WAY], ANSWER_WITHIN)?;
        let is_wrong = wrong >= WRONG_FROM && on_the_way < ON_THE_WAY_BELOW;
        trace::event!(
            "event=page_check wrong={wrong:.2} on_the_way={on_the_way:.2} goes_back={is_wrong}"
        );
        Ok(is_wrong)
    }
}

/// The step that returns to the page before, in the same tab.
pub(super) fn back() -> Result<Next, String> {
    let press = json!({ "steps": [{ "action": "press", "text": BACK_KEYS }] });
    Ok(Next::Act {
        job: String::new(),
        tool: "do",
        work: Work::Steps(steps::parse(&press)?),
        summary: BACK.to_string(),
        verify_after: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str, tabs: usize) -> Page {
        Page {
            url: url.to_string(),
            title: "a title".to_string(),
            tabs,
        }
    }

    #[test]
    fn the_way_back_is_a_step_the_hands_know() {
        let Ok(Next::Act { tool, summary, .. }) = back() else {
            panic!("no step");
        };
        assert_eq!((tool, summary.as_str()), ("do", BACK));
    }

    #[test]
    fn only_another_page_in_the_same_tab_is_judged() {
        let start = page("https://a.example/list", 2);
        assert_eq!(start.led_to(&page("https://a.example/list#end", 2)), None);
        let led = start.led_to(&page("https://a.example/entry", 2)).unwrap();
        assert!(led.told().contains("a.example/entry"));
        assert!(Turn::to_judge("click \"x\"", &led, 0).is_some());
        assert!(Turn::to_judge("click \"x\"", &led, MOST_IN_A_TASK).is_none());
        let tab = start.led_to(&page("https://a.example/entry", 3)).unwrap();
        assert!(tab.told().ends_with("in a new tab."));
        assert!(Turn::to_judge("click \"x\"", &tab, 0).is_none());
    }
}
