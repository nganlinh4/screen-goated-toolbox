//! Wishes that are a single step with a certain effect: bring up a window, switch
//! or close a tab, scroll, pause or resume.
//!
//! Clicks are left out. Asked for the comments of an entry, the judge was sure of
//! its button for a reply.
//!
//! The judge names the step and its target in one pass of about 0.4 seconds.
//! Everything else needs a model that thinks. Used for what the user types, for
//! speech during work, and for the first step of every task (`project/quick.rs`).

use crate::overlay::computer_control::eyes::Snapshot;
use crate::overlay::computer_control::hands::input::Direction;
use crate::overlay::computer_control::hands::{Work, playback};
use crate::overlay::computer_control::judge::{Answers, Batch, Evidence};
use crate::overlay::computer_control::steps::{Action, Plan, Step, Target};

/// Of 74 wishes in English, Korean and Vietnamese, none led to a wrong step. 24
/// of them were a single step, and 3 of those stayed below this.
const SURE_FROM: f64 = 0.8;

const ACTIONS: [&str; 8] = [
    "Anything else: more than one step, a click, typing, reading or finding something out, going to a page \
     or a program that is not open yet, going back, or an answer in words.",
    "Bring one window from the window list to the front.",
    "Switch to one browser tab from the tab list.",
    "Close one browser tab from the tab list.",
    "Scroll the current view once, up, down, left or right.",
    "Pause the media that is playing.",
    "Resume the media that is paused.",
    "Dismiss or close the voice assistant itself.",
];
const DIRECTIONS: [(&str, Direction); 4] = [
    ("Down", Direction::Down),
    ("Up", Direction::Up),
    ("Left", Direction::Left),
    ("Right", Direction::Right),
];
const AMOUNTS: [(&str, u32); 2] = [
    ("A little", 3),
    ("About one screen, or no amount is said", 6),
];
#[derive(Clone, Debug, PartialEq)]
pub(super) enum DirectAction {
    SwitchWindow { title: String },
    SelectTab { tab: String },
    CloseTab { tab: String },
    Scroll { direction: Direction, notches: u32 },
    Playback { action: &'static str },
    EndSession,
}

impl DirectAction {
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::SwitchWindow { .. } => "switch_window",
            Self::SelectTab { .. } => "select_tab",
            Self::CloseTab { .. } => "close_tab",
            Self::Scroll { .. } => "scroll",
            Self::Playback { .. } => "playback",
            Self::EndSession => "end_session",
        }
    }

    pub(super) fn describe(&self) -> String {
        match self {
            Self::SwitchWindow { title } => format!("switch to window {title:?}"),
            Self::SelectTab { tab } => format!("select tab {tab:?}"),
            Self::CloseTab { tab } => format!("close tab {tab:?}"),
            Self::Scroll { direction, .. } => format!("scroll {}", direction.word()),
            Self::Playback { action } => format!("playback {action}"),
            Self::EndSession => "end session".to_string(),
        }
    }

    pub(super) fn to_work(&self) -> Option<Work> {
        let single = |action: Action, target: Target| {
            Some(Work::Steps(Plan {
                app: None,
                steps: vec![Step {
                    action,
                    target,
                    is_optional: false,
                }],
            }))
        };
        match self {
            Self::SwitchWindow { title } => single(
                Action::SwitchTo {
                    window: title.clone(),
                },
                Target::default(),
            ),
            Self::SelectTab { tab } => single(
                Action::SelectTab {
                    tab: strip_active(tab),
                    window: None,
                },
                Target::default(),
            ),
            Self::CloseTab { tab } => single(
                Action::CloseTab {
                    tab: Some(strip_active(tab)),
                    window: None,
                },
                Target::default(),
            ),
            Self::Scroll { direction, notches } => single(
                Action::Scroll {
                    direction: *direction,
                    notches: *notches,
                },
                Target::default(),
            ),
            Self::Playback { action } => playback::direct(action).map(Work::Playback),
            Self::EndSession => None,
        }
    }
}

fn strip_active(tab: &str) -> String {
    tab.strip_suffix(" (active)").unwrap_or(tab).to_string()
}

/// The wish and what there is to act on. Each question is answered on its own, so
/// the one about the step has to know the lists too. Without them it was too
/// unsure to choose a window or a tab.
pub(super) fn evidence(wish: &str, snapshot: &Snapshot) -> Evidence {
    let words = format!(
        "The user wants: {wish}\nPage: {}\nMedia: {}\nOpen windows:\n{}\nTabs of the browser in \
         front:\n{}",
        snapshot.url.as_deref().unwrap_or("none"),
        snapshot.media.as_deref().unwrap_or("none"),
        snapshot.windows.join("\n"),
        snapshot.tabs.join("\n"),
    );
    Evidence::default().text(&words)
}

/// Add the questions about a single step and its target to a batch.
pub(super) fn add_questions(batch: Batch, snapshot: &Snapshot) -> Batch {
    let batch = batch
        .choice(
            "action",
            "What does all of the user's wish come down to?",
            &ACTIONS,
            "Unclear",
        )
        .choice(
            "direction",
            "Which way does the user want to scroll?",
            &DIRECTIONS.map(|(words, _)| words),
            "No scrolling is asked for",
        )
        .choice(
            "amount",
            "How far does the user want to scroll?",
            &AMOUNTS.map(|(words, _)| words),
            "To an end, until something shows, several times, or without stopping",
        );
    let lists = [
        (
            "window",
            "Which open window does the user mean?",
            &snapshot.windows,
            "None of these windows, or more than one",
        ),
        (
            "tab",
            "Which open tab does the user mean?",
            &snapshot.tabs,
            "None of these tabs, or more than one",
        ),
    ];
    lists
        .into_iter()
        .filter(|(_, _, options, _)| !options.is_empty())
        .fold(batch, |batch, (key, question, options, none)| {
            batch.choice(key, question, options, none)
        })
}

/// The one step that is all of the wish, if the judge is sure of it.
pub(super) fn resolve(answers: &Answers, snapshot: &Snapshot) -> Option<DirectAction> {
    let sure = |key: &str, options: usize| {
        let (at, sure) = answers.choice(key, options).ok()??;
        (sure >= SURE_FROM).then_some(at)
    };
    let tab = || Some(snapshot.tabs[sure("tab", snapshot.tabs.len())?].clone());
    match sure("action", ACTIONS.len())? {
        1 => Some(DirectAction::SwitchWindow {
            title: snapshot.windows[sure("window", snapshot.windows.len())?].clone(),
        }),
        2 => Some(DirectAction::SelectTab { tab: tab()? }),
        3 => Some(DirectAction::CloseTab { tab: tab()? }),
        4 => Some(DirectAction::Scroll {
            direction: DIRECTIONS[sure("direction", DIRECTIONS.len())?].1,
            notches: AMOUNTS[sure("amount", AMOUNTS.len())?].1,
        }),
        5 => Some(DirectAction::Playback { action: "pause" }),
        6 => Some(DirectAction::Playback { action: "resume" }),
        7 => Some(DirectAction::EndSession),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn snap() -> Snapshot {
        Snapshot {
            windows: vec!["Editor".into(), "Long Music Video - Browser".into()],
            handles: vec![1, 2],
            tabs: vec!["Home (active)".into(), "Docs".into()],
            controls: Vec::new(),
            url: None,
            cursor: None,
            media: None,
        }
    }

    fn ans(v: serde_json::Value) -> Answers {
        Answers::from_value(v)
    }

    #[test]
    fn high_confidence_action_and_target_resolve_directly() {
        let s = snap();
        let got = resolve(
            &ans(json!({
                "action": { "choice": "n001", "confidence": 0.91 },
                "window": { "choice": "n001", "confidence": 0.88 }
            })),
            &s,
        );
        assert_eq!(
            got,
            Some(DirectAction::SwitchWindow {
                title: "Long Music Video - Browser".into()
            })
        );
    }

    #[test]
    fn a_scroll_needs_both_its_direction_and_its_distance() {
        let answered = |amount: &str| {
            let sure = |choice: &str| json!({ "choice": choice, "confidence": 0.95 });
            let all = json!({
                "action": sure("n004"), "direction": sure("n001"), "amount": sure(amount)
            });
            resolve(&ans(all), &snap())
        };
        let (direction, notches) = (Direction::Up, 3);
        assert_eq!(
            answered("n000"),
            Some(DirectAction::Scroll { direction, notches })
        );
        assert_eq!(answered("z"), None, "to the end is no single step");
    }

    #[test]
    fn chat_multistep_and_low_confidence_route_to_live() {
        let s = snap();
        assert_eq!(
            resolve(
                &ans(json!({
                    "action": { "choice": "n000", "confidence": 0.96 }
                })),
                &s,
            ),
            None
        );
        assert_eq!(
            resolve(
                &ans(json!({
                    "action": { "choice": "n001", "confidence": 0.60 },
                    "window": { "choice": "n001", "confidence": 0.99 }
                })),
                &s,
            ),
            None
        );
        assert_eq!(
            resolve(
                &ans(json!({
                    "action": { "choice": "n007", "confidence": 0.92 }
                })),
                &s,
            ),
            Some(DirectAction::EndSession)
        );
    }
}
