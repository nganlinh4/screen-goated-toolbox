//! Wishes that are a single step with a certain effect: bring up a window, switch
//! or close a tab, scroll, pause or resume.
//!
//! Clicks are left out. Asked for the comments of an entry, the judge was sure of
//! its button for a reply.
//!
//! The judge names the step and its target in one pass of about 0.4 seconds.
//! Everything else needs a model that thinks. Used for what the user types, for
//! speech during work, and for the first step of every task (`project/quick.rs`).

use crate::judge::{Answers, Batch, Evidence};
use crate::key::Direction;
use crate::steps::{Action, Plan, Step, Target};
use crate::types::{PlaybackAction, PlaybackRequest, Snapshot, TabSummary, WindowSummary, Work};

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
pub enum DirectAction {
    SwitchWindow { title: String },
    SelectTab { tab: String },
    CloseTab { tab: String },
    Scroll { direction: Direction, notches: u32 },
    Playback { action: PlaybackAction },
    EndSession,
}

impl DirectAction {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::SwitchWindow { .. } => "switch_window",
            Self::SelectTab { .. } => "select_tab",
            Self::CloseTab { .. } => "close_tab",
            Self::Scroll { .. } => "scroll",
            Self::Playback { .. } => "playback",
            Self::EndSession => "end_session",
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::SwitchWindow { title } => format!("switch to window {title:?}"),
            Self::SelectTab { tab } => format!("select tab {tab:?}"),
            Self::CloseTab { tab } => format!("close tab {tab:?}"),
            Self::Scroll { direction, .. } => format!("scroll {}", direction.word()),
            Self::Playback { action } => format!("playback {action:?}").to_lowercase(),
            Self::EndSession => "end session".to_string(),
        }
    }

    pub fn to_work(&self) -> Option<Work> {
        let single = |action: Action| {
            Some(Work::Steps(Plan {
                app: None,
                steps: vec![Step {
                    action,
                    target: Target::default(),
                    is_optional: false,
                }],
            }))
        };
        match self {
            Self::SwitchWindow { title } => single(Action::SwitchTo {
                window: title.clone(),
            }),
            Self::SelectTab { tab } => single(Action::SelectTab {
                tab: strip_active(tab),
                window: None,
            }),
            Self::CloseTab { tab } => single(Action::CloseTab {
                tab: Some(strip_active(tab)),
                window: None,
            }),
            Self::Scroll { direction, notches } => single(Action::Scroll {
                direction: *direction,
                notches: *notches,
            }),
            Self::Playback { action } => Some(Work::Playback(PlaybackRequest {
                action: action.clone(),
                player: None,
            })),
            Self::EndSession => None,
        }
    }
}

pub(crate) fn window_titles(windows: &[WindowSummary]) -> Vec<String> {
    windows.iter().map(|w| w.title.clone()).collect()
}

pub(crate) fn tab_labels(tabs: &[TabSummary]) -> Vec<String> {
    tabs.iter()
        .map(|tab| {
            if tab.selected {
                format!("{} (active)", tab.title)
            } else {
                tab.title.clone()
            }
        })
        .collect()
}

fn strip_active(tab: &str) -> String {
    tab.strip_suffix(" (active)").unwrap_or(tab).to_string()
}

pub(crate) fn evidence(wish: &str, snapshot: &Snapshot) -> Evidence {
    let windows = window_titles(&snapshot.windows);
    let tabs = tab_labels(&snapshot.tabs);
    let words = format!(
        "The user wants: {wish}\nPage: {}\nMedia: {}\nOpen windows:\n{}\nTabs of the browser in \
         front:\n{}",
        snapshot.url.as_deref().unwrap_or("none"),
        snapshot.media.as_deref().unwrap_or("none"),
        windows.join("\n"),
        tabs.join("\n"),
    );
    Evidence::default().text(&words)
}

pub(crate) fn add_questions(batch: Batch, snapshot: &Snapshot) -> Batch {
    let windows = window_titles(&snapshot.windows);
    let tabs = tab_labels(&snapshot.tabs);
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
    let mut out = batch;
    if !windows.is_empty() {
        out = out.choice(
            "window",
            "Which open window does the user mean?",
            &windows,
            "None of these windows, or more than one",
        );
    }
    if !tabs.is_empty() {
        out = out.choice(
            "tab",
            "Which open tab does the user mean?",
            &tabs,
            "None of these tabs, or more than one",
        );
    }
    out
}

pub(crate) fn resolve(answers: &Answers, snapshot: &Snapshot) -> Option<DirectAction> {
    let sure = |key: &str, options: usize| {
        let (at, sure) = answers.choice(key, options).ok()??;
        (sure >= SURE_FROM).then_some(at)
    };
    let tabs = tab_labels(&snapshot.tabs);
    let tab = || Some(tabs[sure("tab", tabs.len())?].clone());
    match sure("action", ACTIONS.len())? {
        1 => Some(DirectAction::SwitchWindow {
            title: snapshot.windows[sure("window", snapshot.windows.len())?]
                .title
                .clone(),
        }),
        2 => Some(DirectAction::SelectTab { tab: tab()? }),
        3 => Some(DirectAction::CloseTab { tab: tab()? }),
        4 => Some(DirectAction::Scroll {
            direction: DIRECTIONS[sure("direction", DIRECTIONS.len())?].1,
            notches: AMOUNTS[sure("amount", AMOUNTS.len())?].1,
        }),
        5 => Some(DirectAction::Playback {
            action: PlaybackAction::Pause,
        }),
        6 => Some(DirectAction::Playback {
            action: PlaybackAction::Play,
        }),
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
            windows: vec![
                WindowSummary {
                    handle: 1,
                    title: "Editor".into(),
                    ..WindowSummary::default()
                },
                WindowSummary {
                    handle: 2,
                    title: "Browser".into(),
                    ..WindowSummary::default()
                },
            ],
            handles: vec![1, 2],
            tabs: vec![
                TabSummary {
                    title: "Home".into(),
                    selected: true,
                    owner_handle: 2,
                },
                TabSummary {
                    title: "Docs".into(),
                    selected: false,
                    owner_handle: 2,
                },
            ],
            ..Snapshot::default()
        }
    }

    #[test]
    fn high_confidence_action_and_target_resolve_directly() {
        let got = resolve(
            &Answers::from_value(json!({
                "action": { "choice": "n001", "confidence": 0.91 },
                "window": { "choice": "n001", "confidence": 0.88 }
            })),
            &snap(),
        );
        assert_eq!(
            got,
            Some(DirectAction::SwitchWindow {
                title: "Browser".into()
            })
        );
    }

    #[test]
    fn a_scroll_needs_both_its_direction_and_its_distance() {
        let sure = |choice: &str| json!({ "choice": choice, "confidence": 0.95 });
        let answered = |amount: &str| {
            let all = json!({
                "action": sure("n004"), "direction": sure("n001"), "amount": sure(amount)
            });
            resolve(&Answers::from_value(all), &snap())
        };
        assert_eq!(
            answered("n000"),
            Some(DirectAction::Scroll {
                direction: Direction::Up,
                notches: 3
            })
        );
        assert_eq!(answered("z"), None, "to the end is no single step");
    }

    #[test]
    fn chat_multistep_and_low_confidence_route_to_live() {
        let s = snap();
        assert_eq!(
            resolve(
                &Answers::from_value(json!({
                    "action": { "choice": "n000", "confidence": 0.96 }
                })),
                &s,
            ),
            None
        );
        assert_eq!(
            resolve(
                &Answers::from_value(json!({
                    "action": { "choice": "n001", "confidence": 0.60 },
                    "window": { "choice": "n001", "confidence": 0.99 }
                })),
                &s,
            ),
            None
        );
        assert_eq!(
            resolve(
                &Answers::from_value(json!({
                    "action": { "choice": "n007", "confidence": 0.92 }
                })),
                &s,
            ),
            Some(DirectAction::EndSession)
        );
    }
}
