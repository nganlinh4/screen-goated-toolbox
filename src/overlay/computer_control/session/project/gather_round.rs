//! One round of `act(mode="gather")`: look, ask for facts and the next steps.

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::super::mind;
use super::decision::text;
use super::gather::Gather;
use super::schema::gather_schema;
use super::{Next, Thought, trace};
use crate::overlay::computer_control::eyes::{Eyes, Screen, View};
use crate::overlay::computer_control::hands::Work;
use crate::overlay::computer_control::race::Cancel;
use crate::overlay::computer_control::steps::{self, described};

const BRIEF: &str = include_str!("../project.txt");

pub(super) fn run_round(task: &str, record: &str, mut gather: Gather, cancel: &Cancel) -> Thought {
    let view = Screen::in_use().and_then(|screen| Eyes::new()?.look(screen));
    let next = match &view {
        Ok(view) => advance(task, record, &mut gather, view, cancel),
        Err(_) => {
            trace::event!("event=gather_error phase=capture");
            Err(anyhow::anyhow!("observation unavailable"))
        }
    };
    Thought {
        next,
        seen: String::new(),
        view: view.ok(),
        gather: Some(gather),
    }
}

fn advance(
    task: &str,
    record: &str,
    gather: &mut Gather,
    view: &View,
    cancel: &Cancel,
) -> Result<Next> {
    let done = match record {
        "" => "nothing yet",
        record => record,
    };
    let situation = format!(
        "{task}\nWhat was done so far:\n{done}\n{}",
        gather.instruction()
    );
    let answer = ask(&situation, view, cancel)
        .inspect_err(|_| trace::event!("event=gather_error phase=worker"))?;
    gather.advance(read(&answer), &answer, view, task, cancel)
}

fn ask(situation: &str, view: &View, cancel: &Cancel) -> Result<Value> {
    let parts = json!([
        { "text": BRIEF },
        { "text": format!("The screen now. {}", view.notes.trim_end()) },
        mind::sharp_picture_part(&view.jpeg),
        { "text": format!("The task. {situation}") }
    ]);
    let answer = mind::consult(
        parts,
        mind::interactive("MEDIUM"),
        Some(gather_schema()),
        cancel,
    )?;
    serde_json::from_str(&answer).context("read the next steps")
}

fn read(answer: &Value) -> Next {
    match answer["state"].as_str() {
        Some("finished") => return Next::Finished(text(answer, "seen")),
        Some("needs_user") => return Next::NeedsUser(text(answer, "say")),
        _ => {}
    }
    match steps::parse(answer) {
        Ok(plan) => Next::Act {
            job: text(answer, "job"),
            tool: "do",
            summary: described(&plan.steps),
            work: Work::Steps(plan),
            verify_after: true,
        },
        Err(problem) => Next::Unusable(problem),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_becomes_steps_an_end_or_a_question() {
        let steps = json!({ "seen": "empty", "state": "go_on", "job": "Look", "steps": [
            { "action": "scroll", "direction": "down" }
        ]});
        assert!(matches!(read(&steps), Next::Act { job, tool: "do", .. } if job == "Look"));
        let end = json!({ "seen": "All there", "state": "finished" });
        assert!(matches!(read(&end), Next::Finished(seen) if seen == "All there"));
        let blocked = json!({ "seen": "", "state": "needs_user", "say": "Which one?" });
        assert!(matches!(read(&blocked), Next::NeedsUser(what) if what == "Which one?"));
    }
}
