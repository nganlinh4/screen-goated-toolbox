//! What the judge settles in half a second, so that the thinking model, which
//! takes several, decides only where thinking is needed.
//!
//! It works beside the thinking. Whatever it is not sure of, it leaves alone.

use std::time::Duration;

use anyhow::Result;

use super::super::reflex::{self, DirectAction};
use super::core::{CoreInput, task};
use super::effect::Proof;
use super::{Next, detour, direct};
use crate::judge::{Batch, Evidence, Judge};
use crate::steps::described;
use crate::trace_event;
use crate::types::{HostCapabilities, RejectedTarget, Snapshot, View, Work};

const ANSWER_WITHIN: Duration = Duration::from_secs(2);
/// A longer output needs someone who picks out what the user wants to know.
const MOST_TOLD_CHARS: usize = 2_500;

const IS_FULFILLED: &str = "Do the steps that were carried out fulfil everything the user wants, \
    so that nothing is left to do, to find out or to tell them?";
const IS_MISSING: &str = "Is anything the user wants still missing, even a small part of it, or was \
    something done differently than they said?";
/// Eleven fulfilled wishes had 0.81 or more for the first question and 0.24 or
/// less for the second, fifteen others 0.20 or less and 0.73 or more. With what
/// programs printed, eight had 0.75 and 0.13, and eleven others 0.54 and 0.71.
const FULFILLED_FROM: f64 = 0.8;
const MISSING_BELOW: f64 = 0.2;

pub(crate) struct QuickChoice {
    pub next: Next,
    pub rejected: Option<RejectedTarget>,
}

pub(crate) fn answer(input: &CoreInput, view: &View) -> Option<QuickChoice> {
    let asked = task(&input.goal, &input.added);
    let caps = input.runtime.capabilities();
    let settled = if input.round == 1 {
        first_step(&input.judge, &asked, view, caps).map(|opt| {
            opt.map(|next| QuickChoice {
                next,
                rejected: None,
            })
        })
    } else if input.is_proven {
        is_fulfilled(input, &asked).map(|opt| {
            opt.map(|next| QuickChoice {
                next,
                rejected: None,
            })
        })
    } else if let Some(turn) = &input.turn {
        let context = format!("{asked}\n{}", input.context);
        turn.is_wrong(&input.judge, &context, &view.jpeg)
            .map(|is_wrong| {
                is_wrong
                    .then(|| detour::back(&caps.platform).ok())
                    .flatten()
                    .map(|next| QuickChoice {
                        next,
                        rejected: Some(turn.rejected("opened an unintended destination page")),
                    })
            })
    } else {
        return None;
    };
    settled.unwrap_or_else(|error| {
        input.runtime.log(&format!(
            "[Control] the judge could not settle it: {error:#}"
        ));
        None
    })
}

/// Two kinds of short questions at once: about a single step, and about the
/// native functions.
fn first_step(
    judge: &Judge,
    asked: &str,
    view: &View,
    caps: &HostCapabilities,
) -> Result<Option<Next>> {
    let (single, ability) = std::thread::scope(|scope| {
        let ability = scope.spawn(crate::trace::carried(|| {
            direct::ability(judge, asked, view, caps)
        }));
        let single = only_step(judge, asked, &view.snapshot);
        (single, ability.join().unwrap_or(Ok(None)))
    });
    if let Ok(Some(step)) = single {
        return Ok(Some(step));
    }
    match ability? {
        Some(ability) => direct::step(judge, asked, view, caps, ability),
        None => single,
    }
}

/// The step that is all of the wish.
fn only_step(judge: &Judge, asked: &str, screen: &Snapshot) -> Result<Option<Next>> {
    let batch = reflex::add_questions(Batch::default(), screen);
    let answers = judge.decide(reflex::evidence(asked, screen), batch, ANSWER_WITHIN)?;
    let step = reflex::resolve(&answers, screen);
    trace_event!(
        "event=only_step action={}",
        step.as_ref().map_or("none", DirectAction::kind)
    );
    Ok(step.and_then(|step| {
        let work = step.to_work()?;
        let (tool, summary) = match &work {
            Work::Steps(plan) => ("do", described(&plan.steps)),
            _ => ("playback", step.describe()),
        };
        Some(Next::Act {
            job: String::new(),
            tool,
            verify_after: !Proof::of(&work).can_end(),
            work,
            summary,
        })
    }))
}

fn is_fulfilled(input: &CoreInput, asked: &str) -> Result<Option<Next>> {
    let output = input.output.as_deref();
    if output.is_some_and(|output| output.chars().count() > MOST_TOLD_CHARS) {
        return Ok(None);
    }
    let mut words = format!(
        "The user wants: {asked}\nSteps carried out, with their reports:\n{}",
        input.steps.join("\n")
    );
    if let Some(output) = output {
        words.push_str(&format!("\nAll that the latest step printed:\n{output}"));
    }
    let evidence = Evidence::default().text(&words);
    let [fulfilled, missing] =
        input
            .judge
            .ask(evidence, [IS_FULFILLED, IS_MISSING], ANSWER_WITHIN)?;
    let is_over = fulfilled >= FULFILLED_FROM && missing < MISSING_BELOW;
    trace_event!(
        "event=over_check fulfilled={fulfilled:.2} missing={missing:.2} is_over={is_over}"
    );
    Ok(is_over.then(|| {
        Next::Finished(match output {
            Some(output) => format!("Done. This is what came out:\n{output}"),
            None => "Everything asked for is done.".to_string(),
        })
    }))
}
