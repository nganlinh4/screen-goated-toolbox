//! Goes back when a step opened another page than it was meant to.
//!
//! The model that chooses the steps seldom does that by itself. It takes the
//! wrong page for the present state and looks for a way on from there, which
//! once cost nine more steps and left the user's tab in disorder.
//! Builds a concrete [`RejectedTarget`] so retries avoid the same control.

use std::time::Duration;

use anyhow::Result;
use serde_json::json;

use super::Next;
use crate::judge::{Evidence, Judge};
use crate::steps;
use crate::trace_event;
use crate::types::{RejectedTarget, ResolvedTargetInfo, Snapshot, Work};

/// How the step back is called in the record.
pub(crate) const BACK: &str = "go back, because the step before opened the wrong page";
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Led {
    pub from_url: String,
    pub to_url: String,
    pub from: String,
    pub to: String,
    pub in_new_tab: bool,
}

/// Where the browser is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Page {
    url: String,
    title: String,
    tabs: usize,
}

impl Page {
    pub(crate) fn shown_in(snapshot: &Snapshot) -> Option<Self> {
        Some(Self {
            url: snapshot.url.clone()?,
            title: snapshot
                .windows
                .first()
                .map(|w| w.title.clone())
                .unwrap_or_default(),
            tabs: snapshot.tabs.len(),
        })
    }

    /// Another place on the same page is no other page.
    fn address(&self) -> &str {
        self.url.split('#').next().unwrap_or_default()
    }

    pub(crate) fn led_to(&self, now: &Self) -> Option<Led> {
        let named = |page: &Self| format!("{:?} ({})", page.title, page.url);
        (self.address() != now.address()).then(|| Led {
            from_url: self.url.clone(),
            to_url: now.url.clone(),
            from: named(self),
            to: named(now),
            in_new_tab: now.tabs > self.tabs,
        })
    }
}

impl Led {
    /// For the record of the task.
    pub(crate) fn told(&self) -> String {
        let place = if self.in_new_tab { " in a new tab" } else { "" };
        format!("It led from {} to {}{place}.", self.from, self.to)
    }
}

/// A navigation still waiting to be judged for whether it was a wrong detour.
#[derive(Clone, Debug)]
pub(crate) struct Turn {
    pub summary: String,
    pub led: Led,
    pub resolved: Option<ResolvedTargetInfo>,
    pub model_point: Option<(f32, f32)>,
}

impl Turn {
    /// For a step that followed a link. A new tab leaves the page before as it
    /// was.
    pub(crate) fn to_judge(
        summary: &str,
        led: &Led,
        backs: usize,
        resolved: Option<ResolvedTargetInfo>,
        model_point: Option<(f32, f32)>,
    ) -> Option<Self> {
        (!led.in_new_tab && backs < MOST_IN_A_TASK).then(|| Self {
            summary: summary.to_string(),
            led: led.clone(),
            resolved,
            model_point,
        })
    }

    pub(crate) fn is_wrong(&self, judge: &Judge, asked: &str, picture: &[u8]) -> Result<bool> {
        let words = format!(
            "The user wants: {asked}\nThe latest step: {}\nThe page before: {}\nThe page now, in \
             the picture: {}",
            self.summary, self.led.from, self.led.to
        );
        let evidence = Evidence::default().picture(picture).text(&words);
        let [wrong, on_the_way] = judge.ask(evidence, [IS_WRONG, IS_ON_THE_WAY], ANSWER_WITHIN)?;
        let is_wrong = wrong >= WRONG_FROM && on_the_way < ON_THE_WAY_BELOW;
        trace_event!(
            "event=page_check wrong={wrong:.2} on_the_way={on_the_way:.2} goes_back={is_wrong}"
        );
        Ok(is_wrong)
    }

    /// Extract a concrete [`RejectedTarget`] from the preceding click's report
    /// and URL transition so subsequent rounds and pre-click vetting reject it.
    pub(crate) fn rejected(&self, reason: &str) -> RejectedTarget {
        let info = self.resolved.as_ref();
        RejectedTarget {
            from_url: Some(self.led.from_url.clone()),
            resolved_name: info
                .map(|r| r.name.clone())
                .unwrap_or_else(|| self.summary.clone()),
            resolved_kind: info.map(|r| r.kind.clone()).unwrap_or_default(),
            owner: info.and_then(|r| r.owner.clone()),
            mark: info.and_then(|r| r.mark.clone()),
            area: info.and_then(|r| r.area),
            model_point: info.and_then(|r| r.model_point).or(self.model_point),
            dest_url: Some(self.led.to_url.clone()),
            reason: reason.to_string(),
        }
    }
}

pub(crate) fn back(platform: &str) -> Result<Next, String> {
    let keys = if platform.eq_ignore_ascii_case("android") {
        "nav_back"
    } else {
        BACK_KEYS
    };
    let press = json!({ "steps": [{ "action": "press", "text": keys }] });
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
    use crate::types::{Area, WindowSummary};

    fn page(url: &str, tabs: usize) -> Page {
        Page {
            url: url.to_string(),
            title: "a title".to_string(),
            tabs,
        }
    }

    #[test]
    fn the_way_back_is_a_step_the_hands_know() {
        let Ok(Next::Act {
            tool,
            summary,
            work,
            ..
        }) = back("windows")
        else {
            panic!("no step");
        };
        assert_eq!((tool, summary.as_str()), ("do", BACK));
        assert!(matches!(
            work,
            Work::Steps(plan) if matches!(&plan.steps[0].action, crate::steps::Action::Press { keys, .. } if keys == "alt+left")
        ));

        let Ok(Next::Act {
            work: android_work, ..
        }) = back("android")
        else {
            panic!("expected android act step");
        };
        assert!(matches!(
            android_work,
            Work::Steps(plan) if matches!(&plan.steps[0].action, crate::steps::Action::Press { keys, .. } if keys == "nav_back")
        ));
    }

    #[test]
    fn only_another_page_in_the_same_tab_is_judged() {
        let start = page("https://a.example/list", 2);
        assert_eq!(start.led_to(&page("https://a.example/list#end", 2)), None);
        let led = start.led_to(&page("https://a.example/entry", 2)).unwrap();
        assert!(led.told().contains("a.example/entry"));
        assert!(Turn::to_judge("click \"x\"", &led, 0, None, None).is_some());
        assert!(Turn::to_judge("click \"x\"", &led, MOST_IN_A_TASK, None, None).is_none());

        let tab = start.led_to(&page("https://a.example/entry", 3)).unwrap();
        assert!(tab.told().ends_with("in a new tab."));
        assert!(Turn::to_judge("click \"x\"", &tab, 0, None, None).is_none());
    }

    #[test]
    fn turn_rejected_captures_resolved_control_and_destination() {
        let snap = Snapshot {
            url: Some("https://a.example/list".into()),
            windows: vec![WindowSummary {
                title: "List".into(),
                ..WindowSummary::default()
            }],
            ..Snapshot::default()
        };
        let p = Page::shown_in(&snap).unwrap();
        let led = p.led_to(&page("https://a.example/wrong", 0)).unwrap();
        let resolved = ResolvedTargetInfo {
            name: "Item Link".into(),
            kind: "link".into(),
            owner: Some("Card 2".into()),
            mark: Some("id-42".into()),
            area: Some(Area {
                left: 10,
                top: 20,
                width: 100,
                height: 30,
            }),
            model_point: Some((60.0, 35.0)),
            ..ResolvedTargetInfo::default()
        };
        let turn = Turn::to_judge("click \"Item\"", &led, 0, Some(resolved), None).unwrap();
        let rej = turn.rejected("wrong destination page");
        assert_eq!(rej.from_url.as_deref(), Some("https://a.example/list"));
        assert_eq!(rej.dest_url.as_deref(), Some("https://a.example/wrong"));
        assert_eq!(rej.mark.as_deref(), Some("id-42"));
        assert_eq!(rej.owner.as_deref(), Some("Card 2"));
        assert_eq!(rej.resolved_name, "Item Link");
        assert_eq!(rej.model_point, Some((60.0, 35.0)));
    }
}
