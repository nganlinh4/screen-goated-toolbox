//! A task under way: what is known about it and what each report changes.

use std::time::Instant;

use serde_json::{Value, json};

use super::Task;
use super::detour::{self, Led, Page, Turn};
use super::effect::Proof;
use super::fingerprint::MutationScope;
use super::gather::Gather;
use super::record::{self, AttemptTarget, Record, RecordedOutcome};
use crate::eyes_shared::changed;
use crate::hands_shared::is_doubtful;
use crate::steps::Action;
use crate::types::{Picture, RejectedTarget, Report, Screen, View, Work};

/// Steps in a row without any change on the screen.
pub(crate) const MOST_UNCHANGED: usize = 4;

/// Tools that use mouse and keys, so that the screen shows what they did.
pub(crate) fn is_by_hand(tool: &str) -> bool {
    matches!(tool, "do" | "batch")
}

pub(crate) enum State {
    Thinking,
    Acting {
        tool: &'static str,
        summary: String,
        fingerprint: Option<u128>,
        scope: MutationScope,
        verify_after: bool,
        proof: Proof,
        follows_links: bool,
        model_point: Option<(f32, f32)>,
        before: Option<Box<Before>>,
    },
}

/// The screen before a step, to see what it changed.
pub(crate) struct Before {
    screen: Screen,
    glance: Vec<u8>,
    page: Option<Page>,
    url: Option<String>,
}

impl From<&View> for Before {
    fn from(view: &View) -> Self {
        Self {
            screen: view.screen,
            glance: view.glance.clone(),
            page: Page::shown_in(&view.snapshot),
            url: view.snapshot.url.clone(),
        }
    }
}

impl Before {
    fn led_to(&self, now: &View) -> Option<Led> {
        self.page.as_ref()?.led_to(&Page::shown_in(&now.snapshot)?)
    }
}

pub(crate) fn first_model_point(work: &Work) -> Option<(f32, f32)> {
    let Work::Steps(plan) = work else {
        return None;
    };
    plan.steps.iter().find_map(|step| match step.action {
        Action::Click { .. } | Action::Hover | Action::Switch { .. } | Action::PointAt => {
            step.target.point.map(|(x, y)| (x as f32, y as f32))
        }
        _ => None,
    })
}

pub(crate) struct Open {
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
    pub rejected_targets: Vec<RejectedTarget>,
    /// Preserves escalated failure count across the automatic `detour::back()` step.
    preserve_failure_across_back: bool,
    pub resolved_doubted: bool,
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
    pub delayed: bool,
}

pub(crate) enum After {
    GoOn,
    NothingMoves,
    End(Value),
}

impl Open {
    pub(crate) fn new(task: Task, gather: Option<&Value>) -> Self {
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
            rejected_targets: Vec::new(),
            preserve_failure_across_back: false,
            resolved_doubted: false,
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

    pub(crate) fn note(&mut self, report: String) {
        let seen = std::mem::take(&mut self.seen);
        self.record.add(&seen, report, None, false);
    }

    /// Record a wrong-page detour: append the rejected target, increment `failures`
    /// so the next round escalates immediately to `MEDIUM` + `ULTRA_HIGH`, and
    /// preserve `failures` across `detour::back()`'s `status=done`.
    pub(crate) fn note_detour(&mut self, rejected: RejectedTarget) {
        self.failures += 1;
        self.preserve_failure_across_back = true;
        self.record.mark_last_detoured();
        self.rejected_targets.push(rejected);
    }

    pub(crate) fn take_report(&mut self, report: Report) -> Option<After> {
        let State::Acting {
            tool,
            summary,
            fingerprint,
            scope,
            verify_after,
            proof,
            follows_links,
            model_point,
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
        self.output = answer["output"]
            .as_str()
            .filter(|_| is_program)
            .map(str::to_string);

        // Without a picture of the same monitor nobody knows.
        let screens = before
            .as_deref()
            .zip(self.view.as_ref())
            .filter(|(b, a)| b.screen == a.screen);
        let has_changed = screens.map(|(b, a)| changed(&b.glance, &a.glance));
        let led = screens.and_then(|(b, a)| b.led_to(a)).or_else(|| {
            let (Some(from_url), Some(to_url)) = (report.from_url.as_ref(), report.to_url.as_ref())
            else {
                return None;
            };
            let from_base = from_url.split('#').next().unwrap_or_default();
            let to_base = to_url.split('#').next().unwrap_or_default();
            (from_base != to_base).then(|| Led {
                from_url: from_url.clone(),
                to_url: to_url.clone(),
                from: from_url.clone(),
                to: to_url.clone(),
                in_new_tab: report.new_tab,
            })
        });
        let status = answer["status"].as_str();
        if matches!(status, Some("stopped" | "needs_user" | "unverified")) {
            return Some(After::End(answer));
        }
        // An unrelated pixel change cannot establish that the intended target was hit.
        let doubtful = is_doubtful(&answer);
        let worked = status == Some("done") && !doubtful;
        self.count(tool, worked, has_changed);

        let extended = std::mem::take(&mut self.extended);
        let has_output = self.output.as_deref().is_some_and(|s| !s.trim().is_empty());
        self.is_proven = worked && proof.holds(has_changed, has_output);
        let must_look = verify_after || (is_by_hand(tool) && (!proof.can_end() || !self.is_proven));
        if worked && !must_look && !extended {
            return Some(After::End(json!({
                "status": "done",
                "result": record::result(&summary, &answer),
                "next": "Tell the user concisely in their language using ONLY this result."
            })));
        }
        let from_url = report
            .from_url
            .as_deref()
            .or_else(|| before.as_deref().and_then(|b| b.url.as_deref()));
        let resolved = report.resolved_targets.first();
        self.repeats = self
            .record
            .times_or_same_spot(&summary, from_url, resolved, model_point);

        let mut entry = record::entry(&summary, &answer);
        if entry.contains(super::vet::steps::RESOLVED_TARGET_DOUBT) {
            self.resolved_doubted = true;
        }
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
            Turn::to_judge(&summary, &led, backs, resolved.cloned(), model_point)
        });
        if self.repeats > 0 {
            entry.push_str(&format!(
                "\n  This target or spot has now been tried {} times in this task.",
                self.repeats + 1
            ));
        }
        let seen = std::mem::take(&mut self.seen);
        let target = AttemptTarget::from_parts(from_url, resolved, model_point);
        let unproductive = !worked || has_changed == Some(false);
        // Suppress replay of dispatched mutations independently of proof of the whole goal.
        let completed = worked && (!is_by_hand(tool) || has_changed != Some(false));
        self.record.add_with_outcome(
            &seen,
            entry,
            target,
            unproductive,
            RecordedOutcome {
                fingerprint,
                scope,
                completed,
            },
        );

        if self.gather.is_none() && self.unchanged >= MOST_UNCHANGED {
            return Some(After::NothingMoves);
        }
        Some(After::GoOn)
    }

    fn count(&mut self, tool: &str, worked: bool, has_changed: Option<bool>) {
        if !worked {
            self.failures += 1;
        } else if has_changed != Some(false) {
            if std::mem::take(&mut self.preserve_failure_across_back) {
                self.failures = self.failures.max(1);
            } else {
                self.failures = 0;
            }
        }
        // "Done" says that a click or a scroll was made, not that it did anything.
        match has_changed {
            Some(true) => self.unchanged = 0,
            Some(false) if is_by_hand(tool) => self.unchanged += 1,
            _ => {}
        }
    }
}
