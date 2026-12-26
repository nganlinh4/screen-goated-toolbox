//! One round of `act(mode="gather")`: look, ask for facts and the next steps.

use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};

use super::super::mind;
use super::decision::text;
use super::gather::{Gather, GatherEnv};
use super::schema::gather_schema;
use super::{Next, Thought};
use crate::host::{Cancel, HostEyes, HostRuntime, HostTransport};
use crate::steps::{self, described};
use crate::trace_event;
use crate::types::{View, Work};

const BRIEF: &str = include_str!("project.txt");

pub(crate) fn run_round(
    transport: Arc<dyn HostTransport>,
    eyes: Arc<dyn HostEyes>,
    runtime: Arc<dyn HostRuntime>,
    task: &str,
    record: &str,
    mut gather: Gather,
    cancel: &Cancel,
) -> Thought {
    let view = eyes
        .active_screen()
        .and_then(|screen| eyes.look(screen, eyes.cursor_pos()));
    let next = match &view {
        Ok(view) => advance(
            &transport,
            &runtime,
            task,
            record,
            &mut gather,
            view,
            cancel,
        ),
        Err(_) => {
            trace_event!("event=gather_error phase=capture");
            Err(anyhow!("observation unavailable"))
        }
    };
    Thought {
        next,
        seen: String::new(),
        view: view.ok(),
        gather: Some(gather),
        rejected: None,
        pre_vet_answered: false,
        changes_state: false,
    }
}

fn advance(
    transport: &Arc<dyn HostTransport>,
    runtime: &Arc<dyn HostRuntime>,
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
    let answer = ask(transport, runtime, &situation, view, cancel)
        .inspect_err(|_| trace_event!("event=gather_error phase=worker"))?;
    let env = GatherEnv {
        transport,
        runtime,
        cancel,
    };
    gather.advance(&env, read(&answer), &answer, view, task)
}

fn ask(
    transport: &Arc<dyn HostTransport>,
    runtime: &Arc<dyn HostRuntime>,
    situation: &str,
    view: &View,
    cancel: &Cancel,
) -> Result<Value> {
    let parts = json!([
        { "text": BRIEF },
        { "text": format!("The screen now. {}", view.notes.trim_end()) },
        mind::sharp_picture_part(&view.jpeg),
        { "text": format!("The task. {situation}") }
    ]);
    let answer = mind::consult(
        transport,
        runtime,
        parts,
        mind::interactive("MEDIUM"),
        Some(gather_schema()),
        cancel,
    )?;
    serde_json::from_str(&answer).context("read the next steps")
}

pub(crate) fn read(answer: &Value) -> Next {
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
