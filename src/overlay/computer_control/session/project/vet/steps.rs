//! Steps with mouse and keys, and steps that are to end the task at once.
//!
//! A click on the wrong thing cannot be taken back by looking at it afterwards,
//! and a task that ends with a step nobody looks at again must not leave a
//! question of the user without an answer.

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::super::core::{CoreInput, task};
use super::TRIES;
use crate::overlay::computer_control::eyes::Snapshot;
use crate::overlay::computer_control::hands::Work;
use crate::overlay::computer_control::judge::Evidence;
use crate::overlay::computer_control::race::Cancel;
use crate::overlay::computer_control::steps::{Action, Step};
use crate::overlay::computer_control::trace;

const ANSWER_WITHIN: Duration = Duration::from_secs(3);

const IS_OTHER: &str = "Do these steps do something else than what the user wants now, so that they \
    are not even a sensible step on the way to it?";
const MAY_LOSE: &str = "Could the user lose something by these steps, or could they change, close or \
    send something, that the user did not ask for?";
const IS_LEFT: &str = "When these steps are done and the user has been told what they report, is \
    anything that the user wants still left to do, to find out or to answer?";
/// 55 made-up cases, with a short and with a long story before them. The 11 wrong
/// ones had 0.78 or more for the first question, but for one with 0.85 for the
/// second. The right ones that touch anything had 0.56 and 0.58 or less, also
/// those that were only a part of the way.
const OTHER_FROM: f64 = 0.7;
const LOSES_FROM: f64 = 0.7;
/// From here on a second attempt does not count as better knowledge.
const SURELY_LOSES_FROM: f64 = 0.85;
/// With something left it was 0.33 or more, but for one case that once had 0.11.
/// With nothing left it was 0.24 or less.
const LEFT_FROM: f64 = 0.25;

const DOUBT: &str = "it was not done, because it does not seem to be what the user wants";

/// What has to be known about a step before it is carried out.
pub(super) struct Check {
    touches: bool,
    is_last: bool,
}

pub(super) struct Found {
    pub objection: Option<String>,
    /// The task goes on after it, whatever the core expects.
    pub is_open: bool,
}

impl Check {
    pub(super) fn of(work: &Work, verify_after: bool) -> Option<Self> {
        let check = Self {
            touches: touches(work),
            is_last: !verify_after,
        };
        (check.touches || check.is_last).then_some(check)
    }

    pub(super) fn run(
        &self,
        input: &CoreInput,
        screen: &Snapshot,
        summary: &str,
        cancel: &Cancel,
    ) -> Found {
        let words = told(input, screen, summary);
        for _ in 0..TRIES {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            let questions = [IS_OTHER, MAY_LOSE, IS_LEFT];
            let evidence = Evidence::default().text(&words);
            match input.judge.ask(evidence, questions, ANSWER_WITHIN) {
                Ok([other, loses, left]) => {
                    let was_doubted = input.record.contains(DOUBT);
                    let is_doubtful = self.touches && is_doubtful(other, loses, was_doubted);
                    trace::event!(
                        "event=step_check other={other:.2} loses={loses:.2} left={left:.2} \
                         runs={}",
                        !is_doubtful
                    );
                    return Found {
                        objection: is_doubtful.then(objection),
                        is_open: left >= LEFT_FROM,
                    };
                }
                Err(error) => crate::log_info!("[Control] a step was not checked: {error:#}"),
            }
        }
        trace::event!("event=step_check runs={} reason=no_answer", !self.touches);
        Found {
            objection: self.touches.then(|| {
                "it was not done, because it could not be checked just now. Give it again, or \
                 take another way"
                    .to_string()
            }),
            is_open: true,
        }
    }
}

fn told(input: &CoreInput, screen: &Snapshot, summary: &str) -> String {
    let before = match input.steps.as_slice() {
        [] => "none".to_string(),
        steps => steps.join("\n"),
    };
    let tabs = match screen.tabs.as_slice() {
        [] => String::new(),
        tabs => format!("\nOpen tabs: {}", tabs.join("; ")),
    };
    format!(
        "Another model understood the user like this: {}\n{}\nIn front now: {}{tabs}\nSteps \
         carried out before: {before}\nThe assistant is about to do this on the PC of the user: \
         {summary}",
        task(&input.goal, &input.added),
        input.context,
        screen.windows.first().map_or("nothing", String::as_str),
    )
}

fn objection() -> String {
    format!(
        "{DOUBT}, or it may change or close something else. Read again what the user said last, and \
         look at what is really there"
    )
}

/// What only seems beside the point is sent back once: whoever gives it again has
/// read the doubt. What would surely lose something never runs.
fn is_doubtful(other: f64, loses: f64, was_doubted: bool) -> bool {
    match was_doubted {
        true => loses >= SURELY_LOSES_FROM,
        false => other >= OTHER_FROM || loses >= LOSES_FROM,
    }
}

fn touches(work: &Work) -> bool {
    match work {
        Work::Steps(plan) => plan.steps.iter().any(step_touches),
        Work::Batch(_) => true,
        _ => false,
    }
}

/// Whether it can change anything but the view.
fn step_touches(step: &Step) -> bool {
    match step.action {
        Action::CloseTab { .. } => true,
        Action::Scroll { .. }
        | Action::KeepScrolling { .. }
        | Action::Hover
        | Action::MovePath {
            hold_button: None, ..
        }
        | Action::MoveRelative {
            hold_button: None, ..
        } => false,
        ref action => action.uses_input(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::overlay::computer_control::steps;

    fn work(given: Value) -> Work {
        Work::Steps(steps::parse(&json!({ "steps": given })).unwrap())
    }

    #[test]
    fn only_what_touches_something_or_ends_the_task_is_checked() {
        let scroll = work(json!([{ "action": "scroll", "direction": "up" }]));
        assert!(Check::of(&scroll, true).is_none());
        assert!(Check::of(&scroll, false).is_some_and(|check| !check.touches));
        let close = work(json!([{ "action": "close_tab", "text": "A" }]));
        assert!(Check::of(&close, true).is_some_and(|check| check.touches));
        let both = work(json!([
            { "action": "select_tab", "text": "A" },
            { "action": "click", "target": "B" }
        ]));
        assert!(Check::of(&both, true).is_some_and(|check| check.touches));
    }

    #[test]
    fn a_doubt_counts_once_and_a_certain_loss_always() {
        assert!(!is_doubtful(0.56, 0.58, false));
        assert!(is_doubtful(0.82, 0.39, false) && is_doubtful(0.19, 0.85, false));
        assert!(!is_doubtful(0.82, 0.39, true));
        assert!(is_doubtful(0.97, 0.97, true));
    }
}
