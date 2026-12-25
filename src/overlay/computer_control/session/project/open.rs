//! A task under way: what is known about it and what each report changes.

use std::time::Instant;

use serde_json::{Value, json};

use super::Task;
use super::detour::{self, Led, Page, Turn};
use super::effect::Proof;
use super::gather::Gather;
use super::record::{self, Record};
use crate::overlay::computer_control::eyes::{Screen, View, changed};
use crate::overlay::computer_control::hands::{Picture, Report, is_doubtful};

/// Steps in a row without any change on the screen.
pub(super) const MOST_UNCHANGED: usize = 4;

/// Tools that use mouse and keys, so that the screen shows what they did.
pub(super) fn is_by_hand(tool: &str) -> bool {
    matches!(tool, "do" | "batch")
}

pub(super) enum State {
    Thinking,
    Acting {
        tool: &'static str,
        summary: String,
        /// The core wants to see what it did.
        verify_after: bool,
        proof: Proof,
        /// It can open another page only by a link in the tab in front.
        follows_links: bool,
        before: Option<Before>,
    },
}

/// The screen before a step, to see what it changed.
pub(super) struct Before {
    screen: Screen,
    glance: Vec<u8>,
    page: Option<Page>,
}

impl From<&View> for Before {
    fn from(view: &View) -> Self {
        Self {
            screen: view.screen,
            glance: view.glance.clone(),
            page: Page::shown_in(&view.snapshot),
        }
    }
}

impl Before {
    fn led_to(&self, now: &View) -> Option<Led> {
        self.page.as_ref()?.led_to(&Page::shown_in(&now.snapshot)?)
    }
}

pub(super) struct Open {
    pub gather: Option<Gather>,
    pub call: String,
    pub goal: String,
    /// What the user said about it since.
    pub added: Vec<String>,
    pub context: String,
    pub record: Record,
    pub rounds: usize,
    pub failures: usize,
    pub unchanged: usize,
    /// How often the latest step had run in this task before.
    pub repeats: usize,
    /// The latest step opened another page, which may be the wrong one.
    pub turn: Option<Turn>,
    /// The latest step had the effect it was meant to have, for certain.
    pub is_proven: bool,
    /// What the latest step printed, when it was a program.
    pub output: Option<String>,
    pub stumbles: usize,
    pub round_started: Instant,
    pub state: State,
    /// The present screen. Empty as soon as something may have changed it.
    pub view: Option<View>,
    /// The monitor the last look was asked for.
    pub screen: Option<Screen>,
    pub zoom: Option<View>,
    /// More pictures that the latest step made, each with its label.
    pub pictures: Vec<Picture>,
    /// What the latest round saw, for the record.
    pub seen: String,
    /// Steps on the screen ran, so a claimed end gets a second look.
    pub was_visible: bool,
    /// A second look sent the work back already. It does so only once.
    pub was_corrected: bool,
    /// The user went on talking while the hands worked.
    pub extended: bool,
    /// The next report had to wait, so its picture may be old.
    pub delayed: bool,
}

/// What a report leads to.
pub(super) enum After {
    GoOn,
    NothingMoves,
    End(Value),
}

impl Open {
    pub(super) fn new(task: Task, gather: Option<&Value>) -> Self {
        Self {
            gather: gather.map(Gather::new),
            call: task.call,
            goal: task.goal,
            added: Vec::new(),
            context: task.context,
            record: Record::starting_with(task.begun),
            rounds: 0,
            failures: 0,
            unchanged: 0,
            repeats: 0,
            turn: None,
            is_proven: false,
            output: None,
            stumbles: 0,
            round_started: Instant::now(),
            state: State::Thinking,
            view: None,
            screen: None,
            zoom: None,
            pictures: Vec::new(),
            seen: String::new(),
            was_visible: false,
            was_corrected: false,
            extended: false,
            delayed: false,
        }
    }

    pub(super) fn note(&mut self, report: String) {
        let seen = std::mem::take(&mut self.seen);
        self.record.add(&seen, report);
    }

    /// Nothing for a report that nobody waits for any more.
    pub(super) fn take_report(&mut self, report: Report) -> Option<After> {
        let State::Acting {
            tool,
            summary,
            verify_after,
            proof,
            follows_links,
            before,
        } = std::mem::replace(&mut self.state, State::Thinking)
        else {
            return None;
        };
        let answer = report.answer;
        let is_zoomed = answer["zoomed"] == true;
        let is_late = std::mem::take(&mut self.delayed);
        self.screen = match tool {
            "look" => report.view.as_ref().map(|view| view.screen),
            _ => None,
        };
        (self.view, self.zoom) = match report.view {
            view if is_zoomed => (None, view),
            view => (view.filter(|_| !is_late), None),
        };
        self.pictures = report.pictures;
        let is_program = answer["program"].is_string();
        let output = answer["output"].as_str().filter(|_| is_program);
        self.output = output.map(str::to_string);
        // Without a picture of the same monitor nobody knows.
        let screens = before
            .as_ref()
            .zip(self.view.as_ref())
            .filter(|(before, after)| before.screen == after.screen);
        let has_changed = screens.map(|(before, after)| changed(&before.glance, &after.glance));
        let led = screens.and_then(|(before, after)| before.led_to(after));
        let status = answer["status"].as_str();
        if matches!(status, Some("stopped" | "needs_user" | "unverified")) {
            return Some(After::End(answer));
        }
        // A step that may have missed is a failure only if nothing happened.
        let doubtful = is_doubtful(&answer) && has_changed != Some(true);
        let worked = status == Some("done") && !doubtful;
        self.count(tool, worked, has_changed);
        let extended = std::mem::take(&mut self.extended);
        self.is_proven = worked && proof.holds(has_changed, !verify_after);
        let is_in_vain = proof == Proof::Change && has_changed == Some(false);
        let must_look = verify_after || (is_by_hand(tool) && !proof.can_end());
        if worked && !must_look && !extended && !is_in_vain {
            return Some(After::End(json!({
                "status": "done",
                "result": record::result(&summary, &answer),
                "next": "Tell the user concisely in their language using ONLY this result."
            })));
        }
        self.repeats = self.record.times(&summary);
        let mut entry = record::entry(&summary, &answer);
        // "Done" says that a click or a scroll was made, not that it did anything.
        match has_changed {
            Some(true) if proof == Proof::Change => entry.push_str("\n  The view moved."),
            Some(true) if proof == Proof::Keys => entry.push_str("\n  The screen changed."),
            Some(false) if is_by_hand(tool) => entry.push_str("\n  Nothing on the screen changed."),
            _ => {}
        }
        if let Some(led) = &led {
            entry.push_str(&format!("\n  {}", led.told()));
        }
        self.turn = led.filter(|_| follows_links).and_then(|led| {
            let backs = self.record.times(detour::BACK);
            Turn::to_judge(&summary, &led, backs)
        });
        if self.repeats > 0 {
            entry.push_str(&format!(
                "\n  This very step has now run {} times in this task.",
                self.repeats + 1
            ));
        }
        self.note(entry);
        if self.gather.is_none() && self.unchanged >= MOST_UNCHANGED {
            return Some(After::NothingMoves);
        }
        Some(After::GoOn)
    }

    fn count(&mut self, tool: &str, worked: bool, has_changed: Option<bool>) {
        if !worked {
            self.failures += 1;
        } else if has_changed != Some(false) {
            self.failures = 0;
        }
        match has_changed {
            Some(true) => self.unchanged = 0,
            Some(false) if is_by_hand(tool) => self.unchanged += 1,
            _ => {}
        }
    }
}
