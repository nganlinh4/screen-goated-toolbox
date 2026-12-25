//! Carries out desktop tasks round by round: think, act, look at the effect.
//!
//! 1. `act` (default): the Action Core (`core.rs`), a vision model that uses
//!    every tool of the `hands`.
//! 2. `gather`: checked collection of facts over several views.

mod core;
mod core_schema;
mod decision;
mod detour;
mod direct;
mod effect;
mod gather;
mod gather_round;
mod open;
mod quick;
mod record;
mod schema;
mod vet;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};

use super::errand::Errand;
use crate::overlay::computer_control::eyes::View;
use crate::overlay::computer_control::hands::reins::Stopped;
use crate::overlay::computer_control::hands::{Report, Work, batch_progress};
use crate::overlay::computer_control::judge::Judge;
use crate::overlay::computer_control::race::Cancel;
use crate::overlay::computer_control::trace;
use core::{CoreInput, CoreOutput, run_round};
use effect::Proof;
use gather::Gather;
use open::{After, Before, Open, State, is_by_hand};
pub(super) use record::keep_end;

const MOST_ROUNDS: usize = 16;
const MOST_GATHER_ROUNDS: usize = 40;
/// Failures in a row, without one step in between that worked.
const MOST_FAILURES: usize = 6;
/// A service that refused at once may answer a moment later. One that took
/// long has used up the user's patience already.
const MOST_STUMBLES: usize = 2;
const WORTH_ASKING_AGAIN: Duration = Duration::from_secs(12);
const BETWEEN_STUMBLES: Duration = Duration::from_millis(1500);
/// How much of the record the voice model hears about.
const TOLD_ENTRIES: usize = 6;

pub(super) fn act_tool() -> Value {
    core::act_tool()
}

/// What the Action Core must answer with, to try it outside the app.
#[cfg(test)]
pub(super) fn core_schema() -> Value {
    core_schema::schema()
}

/// A task as the voice model or the user gave it.
pub(super) struct Task {
    /// The provider's id of the call that waits for the result.
    pub call: String,
    pub goal: String,
    pub context: String,
    /// What was done before this job began, if anything.
    pub begun: Option<String>,
}

/// What the job needs next from the conversation.
pub(super) enum Move {
    /// A single desktop/native tool operation for `Hands`, plus the picture it used.
    Act(Box<Round>),
    /// It is over, or needs the user.
    Tell(Box<Told>),
}

pub(super) struct Round {
    pub job: String,
    pub tool: &'static str,
    pub work: Work,
    pub view: Option<View>,
}

/// The end of a job, for the live voice front-end.
pub(super) struct Told {
    pub call: String,
    pub answer: Value,
    pub view: Option<View>,
}

struct Thought {
    next: Result<Next>,
    seen: String,
    view: Option<View>,
    gather: Option<Gather>,
}

enum Next {
    Act {
        job: String,
        tool: &'static str,
        work: Work,
        summary: String,
        verify_after: bool,
    },
    /// Something was found out or drawn without the hands.
    Note(String),
    Finished(String),
    Unverified,
    Faulty(String),
    NeedsUser(String),
    Unusable(String),
}

type CoreRound = dyn Fn(CoreInput, &Cancel) -> CoreOutput + Send + Sync;

pub(super) struct Project {
    judge: Judge,
    core: Arc<CoreRound>,
    open: Option<Open>,
    thought: Errand<Thought>,
    cancel: Cancel,
    told: Option<Told>,
}

impl Project {
    pub(super) fn new(judge: Judge) -> Self {
        Self::with_core(judge, Arc::new(run_round))
    }

    fn with_core(judge: Judge, core: Arc<CoreRound>) -> Self {
        Self {
            judge,
            core,
            open: None,
            thought: Errand::new(),
            cancel: Cancel::default(),
            told: None,
        }
    }

    /// Start a task. `gather` holds the arguments of a call that asked for a
    /// checked collection of facts.
    pub(super) fn start(&mut self, task: Task, gather: Option<&Value>) {
        self.forget();
        self.open = Some(Open::new(task, gather));
        self.think(Duration::ZERO);
    }

    /// The user said more about the running task, and `call` waits for its
    /// result from now on. Returns the call that waited before.
    /// `context` is the conversation up to these words.
    pub(super) fn extend(&mut self, call: String, goal: &str, context: String) -> Option<String> {
        let open = self.open.as_mut()?;
        open.context = context;
        let is_new = goal != open.goal && !open.added.iter().any(|words| words == goal);
        if is_new {
            open.added.push(goal.to_string());
            (open.rounds, open.failures) = (0, 0);
            (open.unchanged, open.repeats) = (0, 0);
            open.was_corrected = false;
        }
        let before = std::mem::replace(&mut open.call, call);
        if is_new && matches!(open.state, State::Thinking) {
            // A decision without these words is worth nothing.
            self.think_again();
        } else {
            open.extended |= is_new;
        }
        Some(before)
    }

    pub(super) fn is_gathering(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.gather.is_some())
    }

    pub(super) fn progress(&self) -> Option<String> {
        let open = self.open.as_ref()?;
        let stage = match &open.state {
            State::Thinking => "inspecting or planning",
            State::Acting { summary, .. } => summary.as_str(),
        };
        let pass = batch_progress()
            .map(|pass| format!(" ({pass})"))
            .unwrap_or_default();
        let observations = open
            .gather
            .as_ref()
            .map(Gather::progress)
            .unwrap_or_default();
        Some(format!(
            "Not finished yet: {}\nNow in round {}: {stage}{pass}. {observations}Reports so far: {}",
            core::task(&open.goal, &open.added),
            open.rounds,
            open.record.brief(3).join("\n")
        ))
    }

    pub(super) fn is_busy(&self) -> bool {
        self.told.is_some() || self.open.is_some()
    }

    pub(super) fn forget(&mut self) {
        self.withdraw_thought();
        self.open = None;
        self.told = None;
    }

    /// End it because the user took over, and say so.
    pub(super) fn stop(&mut self, why: Stopped) {
        self.end(json!({
            "status": "stopped",
            "because": why.reason(),
            "next": "Do not continue on your own. Follow what the user says next."
        }));
    }

    /// Reports wait while the user talks, and the screen goes on.
    pub(super) fn reports_wait(&mut self) {
        if let Some(open) = &mut self.open {
            open.delayed = true;
        }
    }

    /// A finished job that nobody was told about yet.
    pub(super) fn ended(&mut self) -> Option<Told> {
        self.told.take()
    }

    pub(super) fn next(&mut self) -> Option<Move> {
        if let Some(told) = self.told.take() {
            return Some(Move::Tell(Box::new(told)));
        }
        let Thought {
            next,
            seen,
            view,
            gather,
        } = self.thought.next()?;
        let open = self.open.as_mut()?;
        trace::event!(
            "event=round_result round={} core={} outcome={} picture={}",
            open.rounds,
            open.gather.is_none(),
            outcome(&next),
            view.is_some()
        );
        open.gather = gather;
        open.view = view;
        open.seen = seen;
        if next.is_ok() {
            open.stumbles = 0;
        }
        match next {
            Ok(Next::Act {
                job,
                tool,
                work,
                summary,
                verify_after,
            }) => {
                let view = open.view.take();
                open.was_visible |= is_by_hand(tool);
                open.state = State::Acting {
                    tool,
                    summary,
                    verify_after,
                    proof: Proof::of(&work),
                    follows_links: effect::follows_links_only(&work),
                    before: view.as_ref().map(Before::from),
                };
                return Some(Move::Act(Box::new(Round {
                    job,
                    tool,
                    work,
                    view,
                })));
            }
            Ok(Next::Note(note)) => {
                open.note(note);
                self.think_again();
            }
            Ok(Next::Unusable(problem)) => {
                open.failures += 1;
                open.note(format!("- A step could not run: {problem}"));
                self.think_again();
            }
            Ok(Next::Faulty(faults)) => {
                open.failures += 1;
                open.was_corrected = true;
                open.note(format!(
                    "- You called it finished, but a closer look found: {faults}"
                ));
                self.think_again();
            }
            Ok(Next::Finished(result)) if open.gather.is_some() => self.end(json!({
                "status": "done",
                "gathered": true,
                "result": result,
                "next": "This is the independently checked answer. Reply concisely in the user's language using only this result. Do not repeat the task."
            })),
            Ok(Next::Finished(result)) => {
                // Without its steps the voice model denied what it had done.
                let steps = open.record.own_steps(TOLD_ENTRIES);
                self.end(json!({
                "status": "done",
                "result": result,
                "steps_taken": steps,
                "next": "Tell the user the result concisely in their language, using ONLY this. The steps are for later questions."
                }));
            }
            Ok(Next::Unverified) => self.fall_short(
                "Could not verify completion.",
                "Tell the user honestly what happened and what remains.",
            ),
            Ok(Next::NeedsUser(what)) => self.end(json!({
                "status": "needs_user",
                "what": what,
                "next": "Tell the user honestly in one short sentence what is blocked or needed."
            })),
            Err(error) => self.stumble(&error),
        }
        self.told.take().map(Box::new).map(Move::Tell)
    }

    /// No decision came. The task is not to blame, so it may get another try.
    fn stumble(&mut self, error: &anyhow::Error) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        crate::log_info!("[Control] no decision for the next step: {error:#}");
        open.stumbles += 1;
        if open.stumbles <= MOST_STUMBLES && open.round_started.elapsed() < WORTH_ASKING_AGAIN {
            open.view = None;
            self.think(BETWEEN_STUMBLES);
        } else if open.gather.is_some() {
            trace::event!("event=gather_unverified");
            self.fall_short(
                "Could not verify the full requested scope.",
                "Explain the limitation. Do not guess, claim completion or repeat the action.",
            );
        } else {
            let history = open.record.brief(TOLD_ENTRIES);
            self.end(json!({
                "status": "problem",
                "problem": format!("No decision for the next step came: {error:#}"),
                "history": history,
                "next": "Tell the user briefly that the task could not go on, and how far it came."
            }));
        }
    }

    pub(super) fn reported(&mut self, report: Report) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        match open.take_report(report) {
            None => {}
            Some(After::End(answer)) => self.end(answer),
            Some(After::NothingMoves) => self.fall_short(
                "Several steps on the screen in a row changed nothing.",
                "Tell the user honestly that the screen did not respond and summarize what was tried.",
            ),
            Some(After::GoOn) => self.think(Duration::ZERO),
        }
    }

    fn fall_short(&mut self, problem: &str, next: &str) {
        let history = self
            .open
            .as_ref()
            .map(|open| open.record.brief(TOLD_ENTRIES))
            .unwrap_or_default();
        self.end(json!({
            "status": "unverified",
            "problem": problem,
            "history": history,
            "next": next
        }));
    }

    fn end(&mut self, answer: Value) {
        self.withdraw_thought();
        let Some(open) = self.open.take() else {
            return;
        };
        self.told = Some(Told {
            call: open.call,
            answer,
            view: open.view,
        });
    }

    fn withdraw_thought(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.thought.forget();
    }

    /// The last round took a while without the hands, so the screen may differ.
    fn think_again(&mut self) {
        if let Some(open) = &mut self.open {
            open.view = None;
        }
        self.think(Duration::ZERO);
    }

    fn think(&mut self, wait_first: Duration) {
        self.withdraw_thought();
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let max_rounds = match open.gather {
            Some(_) => MOST_GATHER_ROUNDS,
            None => MOST_ROUNDS,
        };
        if open.rounds >= max_rounds || open.failures > MOST_FAILURES {
            trace::event!(
                "event=round_limit rounds={} failures={}",
                open.rounds,
                open.failures
            );
            self.fall_short(
                "The requested task did not finish within the step budget.",
                "Tell the user honestly how far it came and what blocked completion.",
            );
            return;
        }
        open.rounds += 1;
        open.round_started = Instant::now();
        open.state = State::Thinking;
        self.cancel = Cancel::default();
        let cancel = Arc::clone(&self.cancel);
        trace::event!(
            "event=round_start round={} core={} failures={}",
            open.rounds,
            open.gather.is_none(),
            open.failures
        );
        let record = open.record.in_full();
        if let Some(gather) = open.gather.clone() {
            let task = open.goal.clone();
            self.thought
                .start(move || gather_round::run_round(&task, &record, gather, &cancel));
            return;
        }
        let input = CoreInput {
            judge: self.judge.clone(),
            goal: open.goal.clone(),
            added: open.added.clone(),
            context: open.context.clone(),
            record,
            round: open.rounds,
            max_rounds,
            failures: open.failures,
            unchanged: open.unchanged,
            repeats: open.repeats,
            turn: open.turn.take(),
            is_proven: std::mem::take(&mut open.is_proven),
            output: open.output.take(),
            steps: open.record.own_steps(TOLD_ENTRIES),
            view: open.view.take(),
            screen: open.screen,
            zoom: open.zoom.take(),
            pictures: std::mem::take(&mut open.pictures),
            second_look: open.was_visible && !open.was_corrected,
            wait_first,
        };
        let core = Arc::clone(&self.core);
        self.thought.start(move || {
            let out = core(input, &cancel);
            Thought {
                next: out.next,
                seen: out.seen,
                view: out.view,
                gather: None,
            }
        });
    }
}

fn outcome(next: &Result<Next>) -> &'static str {
    match next {
        Ok(Next::Act { .. }) => "act",
        Ok(Next::Note(_)) => "note",
        Ok(Next::Faulty(_)) => "faulty",
        Ok(Next::Unusable(_)) => "invalid",
        Ok(Next::Finished(_)) => "finished",
        Ok(Next::Unverified) => "unverified",
        Ok(Next::NeedsUser(_)) => "needs_user",
        Err(_) => "error",
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        self.forget();
    }
}

#[cfg(test)]
mod tests;
