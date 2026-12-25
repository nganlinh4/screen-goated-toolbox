//! What the judge settles in half a second, so that the thinking model, which
//! takes several, decides only where thinking is needed.
//!
//! It works beside the thinking. Whatever it is not sure of, it leaves alone.

use std::time::Duration;

use anyhow::Result;

use super::core::{CoreInput, task};
use super::effect::Proof;
use super::{Next, detour};
use crate::overlay::computer_control::eyes::{Snapshot, View};
use crate::overlay::computer_control::hands::Work;
use crate::overlay::computer_control::judge::{Batch, Evidence, Judge};
use crate::overlay::computer_control::session::reflex::{self, DirectAction};
use crate::overlay::computer_control::steps::described;
use crate::overlay::computer_control::trace;

const ANSWER_WITHIN: Duration = Duration::from_secs(2);

const IS_FULFILLED: &str = "Do the steps that were carried out fulfil everything the user wants, \
    so that nothing is left to do, to find out or to tell them?";
const IS_MISSING: &str = "Is anything the user wants still missing, even a small part of it, or was \
    something done differently than they said?";
/// Eleven fulfilled wishes had 0.81 or more for the first question and 0.24 or
/// less for the second, fifteen others 0.20 or less and 0.73 or more.
const FULFILLED_FROM: f64 = 0.8;
const MISSING_BELOW: f64 = 0.2;

pub(super) fn answer(input: &CoreInput, view: &View) -> Option<Next> {
    let asked = task(&input.goal, &input.added);
    let settled = if input.round == 1 {
        only_step(&input.judge, &asked, &view.snapshot)
    } else if input.is_proven {
        is_fulfilled(&input.judge, &asked, &input.steps)
            .map(|is_over| is_over.then(|| Next::Finished("Everything asked for is done.".into())))
    } else if let Some(turn) = &input.turn {
        let asked = format!("{asked}\n{}", input.context);
        turn.is_wrong(&input.judge, &asked, &view.jpeg)
            .map(|is_wrong| is_wrong.then(|| detour::back().ok()).flatten())
    } else {
        return None;
    };
    settled.unwrap_or_else(|error| {
        crate::log_info!("[Control] the judge could not settle it: {error:#}");
        None
    })
}

/// The step that is all of the wish.
fn only_step(judge: &Judge, asked: &str, screen: &Snapshot) -> Result<Option<Next>> {
    let batch = reflex::add_questions(Batch::default(), screen);
    let answers = judge.decide(reflex::evidence(asked, screen), batch, ANSWER_WITHIN)?;
    let step = reflex::resolve(&answers, screen);
    trace::event!(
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
            // The voice model named the task already.
            job: String::new(),
            tool,
            verify_after: !Proof::of(&work).can_end(),
            work,
            summary,
        })
    }))
}

fn is_fulfilled(judge: &Judge, asked: &str, steps: &[String]) -> Result<bool> {
    let words = format!(
        "The user wants: {asked}\nSteps carried out, with their reports:\n{}",
        steps.join("\n")
    );
    let evidence = Evidence::default().text(&words);
    let [fulfilled, missing] = judge.ask(evidence, [IS_FULFILLED, IS_MISSING], ANSWER_WITHIN)?;
    let is_over = fulfilled >= FULFILLED_FROM && missing < MISSING_BELOW;
    trace::event!(
        "event=over_check fulfilled={fulfilled:.2} missing={missing:.2} is_over={is_over}"
    );
    Ok(is_over)
}
