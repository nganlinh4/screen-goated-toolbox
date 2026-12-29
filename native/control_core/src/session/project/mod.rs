//! Carries out tasks round by round: think, act, look at the effect.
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
mod fingerprint;
mod gather;
mod gather_round;
mod open;
mod parsers;
mod quick;
mod record;
mod schema;
pub mod vet;

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};

use super::errand::Errand;
use crate::host::{Cancel, Host};
use crate::judge::Judge;
use crate::trace_event;
use crate::types::{RejectedTarget, Report, Stopped, View, Work};
pub use core::act_tool;
use core::{CoreInput, CoreOutput, build_input_host, run_round};
pub use core_schema::schema as core_schema;
use effect::Proof;
use gather::Gather;
use open::{After, Before, Open, State, first_model_point, is_by_hand};
#[cfg(test)]
pub(crate) use parsers::parse_system;
pub(crate) use record::keep_end;

const MOST_ROUNDS: usize = 16;
const MOST_GATHER_ROUNDS: usize = 40;
/// Failures in a row, without one step in between that worked.
const MOST_FAILURES: usize = 6;
/// A service that refused at once may answer a moment later. One that took
/// long has used up the user's patience already.
const MOST_STUMBLES: usize = 1;
const WORTH_ASKING_AGAIN: Duration = Duration::from_secs(12);
const BETWEEN_STUMBLES: Duration = Duration::from_millis(1_500);
/// How much of the record the voice model hears about.
const TOLD_ENTRIES: usize = 6;

/// A task as the voice model or the user gave it.
pub(crate) struct Task {
    /// The provider's id of the call that waits for the result.
    pub call: String,
    pub goal: String,
    pub context: String,
    /// What was done before this job began, if anything.
    pub begun: Option<String>,
}

/// What the job needs next from the conversation.
pub(crate) enum Move {
    /// A single desktop/native tool operation for `Hands`, plus the picture it used.
    Act(Box<Round>),
    /// It is over, or needs the user.
    Tell(Box<Told>),
}

pub(crate) struct Round {
    pub job: String,
    pub goal: String,
    pub tool: &'static str,
    pub work: Work,
    pub view: Option<View>,
    pub rejected_targets: Vec<RejectedTarget>,
    pub pre_vet_answered: bool,
    pub changes_state: bool,
    pub resolved_doubted: bool,
}

/// The end of a job, for the live voice front-end.
pub(crate) struct Told {
    pub call: String,
    pub answer: Value,
    pub view: Option<View>,
}

pub(crate) struct Thought {
    pub next: Result<Next>,
    pub seen: String,
    pub view: Option<View>,
    pub gather: Option<Gather>,
    pub rejected: Option<RejectedTarget>,
    pub pre_vet_answered: bool,
    pub changes_state: bool,
}

pub(crate) enum Next {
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

pub(crate) struct Project {
    host: Host,
    judge: Judge,
    core: Arc<CoreRound>,
    open: Option<Open>,
    thought: Errand<Thought>,
    cancel: Cancel,
    told: Option<Told>,
}

impl Project {
    pub(crate) fn new(host: Host, judge: Judge) -> Self {
        Self::with_core(host, judge, Arc::new(run_round))
    }

    #[cfg(test)]
    pub(crate) fn with_core(host: Host, judge: Judge, core: Arc<CoreRound>) -> Self {
        Self {
            host,
            judge,
            core,
            open: None,
            thought: Errand::new(),
            cancel: Cancel::new(),
            told: None,
        }
    }

    #[cfg(not(test))]
    fn with_core(host: Host, judge: Judge, core: Arc<CoreRound>) -> Self {
        Self {
            host,
            judge,
            core,
            open: None,
            thought: Errand::new(),
            cancel: Cancel::new(),
            told: None,
        }
    }

    pub(crate) fn start(&mut self, task: Task, gather: Option<&Value>) {
        self.forget();
        self.open = Some(Open::new(task, gather));
        self.think(Duration::ZERO);
    }

    pub(crate) fn extend(&mut self, call: String, goal: &str, context: String) -> Option<String> {
        let open = self.open.as_mut()?;
        open.context = context;
        let is_new = goal != open.goal && !open.added.iter().any(|words| words == goal);
        if is_new {
            open.added.push(goal.to_string());
            (open.rounds, open.failures) = (0, 0);
            (open.unchanged, open.repeats) = (0, 0);
            open.was_corrected = false;
            open.resolved_doubted = false;
        }
        let before = std::mem::replace(&mut open.call, call);
        if is_new && matches!(open.state, State::Thinking) {
            self.think_again();
        } else {
            open.extended |= is_new;
        }
        Some(before)
    }

    pub(crate) fn is_gathering(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.gather.is_some())
    }

    pub(crate) fn progress(&self) -> Option<String> {
        let open = self.open.as_ref()?;
        let stage = match &open.state {
            State::Thinking => "inspecting or planning",
            State::Acting { summary, .. } => summary.as_str(),
        };
        let pass = self
            .host
            .hands
            .batch_progress()
            .map(|p| format!(" ({p})"))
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

    pub(crate) fn is_busy(&self) -> bool {
        self.told.is_some() || self.open.is_some()
    }

    pub(crate) fn forget(&mut self) {
        self.withdraw_thought();
        self.open = None;
        self.told = None;
    }

    pub(crate) fn stop(&mut self, why: Stopped) {
        self.end(json!({
            "status": "stopped",
            "because": why.reason(),
            "next": "Do not continue on your own. Follow what the user says next."
        }));
    }

    pub(crate) fn reports_wait(&mut self) {
        if let Some(open) = &mut self.open {
            open.delayed = true;
        }
    }

    pub(crate) fn ended(&mut self) -> Option<Told> {
        self.told.take()
    }

    pub(crate) fn next(&mut self) -> Option<Move> {
        if let Some(told) = self.told.take() {
            return Some(Move::Tell(Box::new(told)));
        }
        let Thought {
            next,
            seen,
            view,
            gather,
            rejected,
            pre_vet_answered,
            changes_state,
        } = self.thought.next()?;
        let open = self.open.as_mut()?;
        trace_event!(
            "event=round_result round={} core={} outcome={} picture={}",
            open.rounds,
            open.gather.is_none(),
            outcome(&next),
            view.is_some()
        );
        open.gather = gather;
        open.view = view;
        open.seen = seen;
        if let Some(rejected) = rejected {
            open.note_detour(rejected);
        }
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
                let model_point = first_model_point(&work);
                let fingerprint = Some(fingerprint::of_work(tool, &work));
                let scope = fingerprint::scope_of_work(&work);
                let rejected_targets = open.rejected_targets.clone();
                open.state = State::Acting {
                    tool,
                    summary,
                    fingerprint,
                    scope,
                    verify_after,
                    proof: Proof::of(&work),
                    follows_links: effect::follows_links_only(&work),
                    model_point,
                    before: view.as_ref().map(|v| Box::new(Before::from(v))),
                };
                return Some(Move::Act(Box::new(Round {
                    job,
                    goal: core::task(&open.goal, &open.added),
                    tool,
                    work,
                    view,
                    rejected_targets,
                    pre_vet_answered,
                    changes_state,
                    resolved_doubted: open.resolved_doubted,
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

    fn stumble(&mut self, error: &anyhow::Error) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        self.host.runtime.log(&format!(
            "[Control] no decision for the next step: {error:#}"
        ));
        open.stumbles += 1;
        if open.stumbles <= MOST_STUMBLES && open.round_started.elapsed() < WORTH_ASKING_AGAIN {
            open.view = None;
            self.think(BETWEEN_STUMBLES);
        } else if open.gather.is_some() {
            trace_event!("event=gather_unverified");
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

    pub(crate) fn reported(&mut self, report: Report) {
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
        self.cancel.set();
        self.thought.forget();
    }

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
            trace_event!(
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
        self.cancel = Cancel::new();
        let cancel = self.cancel.clone();
        trace_event!(
            "event=round_start round={} core={} failures={}",
            open.rounds,
            open.gather.is_none(),
            open.failures
        );
        let record = open.record.in_full();
        let deps = build_input_host(&self.host);
        if let Some(gather) = open.gather.clone() {
            let task = open.goal.clone();
            self.thought.start(move || {
                gather_round::run_round(
                    deps.transport,
                    deps.eyes,
                    deps.runtime,
                    &task,
                    &record,
                    gather,
                    &cancel,
                )
            });
            return;
        }
        let input = CoreInput {
            judge: self.judge.clone(),
            transport: deps.transport,
            eyes: deps.eyes,
            stage: deps.stage,
            runtime: deps.runtime,
            goal: open.goal.clone(),
            added: open.added.clone(),
            context: open.context.clone(),
            record,
            completed_fingerprints: open.record.completed_fingerprints(),
            round: open.rounds,
            max_rounds,
            failures: open.failures,
            unchanged: open.unchanged,
            repeats: open.repeats,
            turn: open.turn.take(),
            rejected_targets: open.rejected_targets.clone(),
            is_proven: std::mem::take(&mut open.is_proven),
            output: open.output.take(),
            steps: open.record.own_steps(TOLD_ENTRIES),
            view: open.view.take(),
            screen: open.screen,
            zoom: open.zoom.take(),
            pictures: std::mem::take(&mut open.pictures),
            second_look: open.was_visible && !open.was_corrected,
            was_corrected: open.was_corrected,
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
                rejected: out.rejected,
                pre_vet_answered: out.pre_vet_answered,
                changes_state: out.changes_state,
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
