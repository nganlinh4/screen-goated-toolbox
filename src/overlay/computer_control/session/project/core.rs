//! One round of the Action Core: look at the screen, think, decide.
//!
//! A strong vision model sees the picture, the named controls and the record of
//! the job, and answers with one tool call or an end. The `hands` carry it out;
//! the next round judges the effect.

use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};

use super::super::{mind, review};
use super::detour::Turn;
use super::{Next, core_schema, decision, quick, vet};
use crate::overlay::computer_control::eyes::{Eyes, PageText, Screen, View, text_in_front};
use crate::overlay::computer_control::hands::{Picture, Work};
use crate::overlay::computer_control::judge::Judge;
use crate::overlay::computer_control::race::Cancel;
use crate::overlay::computer_control::{diary, trace};

const PROMPT: &str = include_str!("core_prompt.txt");
const CANCEL_CHECK: Duration = Duration::from_millis(50);
const DECIDED_CHECK: Duration = Duration::from_millis(15);
/// A step that ran this often before deserves a closer look and more thought.
const GOES_IN_CIRCLES: usize = 2;

/// Tool declaration exposed to the voice front-end to hand every desktop
/// action, inspection, drawing or command to the Action Core.
pub(in crate::overlay::computer_control::session) fn act_tool() -> Value {
    json!({
        "name": "act",
        "description": "Ask the Action Core, which sees the screen and does everything on the \
            computer: look, read, find, count, compare, explain what is there, show or mark it, \
            open, click, type, scroll, control windows and media, search the web, work with \
            files, run commands. Call it immediately for every request and every question that \
            depends on what is on the computer. While a task is running, call it again with \
            whatever the user adds, completes or corrects: that joins the running task.",
        "parameters": {
            "type": "OBJECT",
            "required": ["goal", "job"],
            "properties": {
                "goal": {
                    "type": "STRING",
                    "description": "The outcome the user wants, complete and self-contained, in their own words, with all constraints, corrections, target details, or text to enter. Not which control to use."
                },
                "job": {
                    "type": "STRING",
                    "description": "Two to four words describing the task in the user's language; shown under the orb."
                },
                "mode": {
                    "type": "STRING",
                    "enum": ["act", "gather"],
                    "description": "Default act. Use gather only when completeness or an exact verified count/list across multiple scrolled views is required."
                },
                "count": {
                    "type": "INTEGER",
                    "description": "Only with mode=gather when the user requires an exact number of results."
                }
            }
        }
    })
}

/// What one round works with.
pub(super) struct CoreInput {
    pub judge: Judge,
    pub goal: String,
    /// What the user said after the job had begun.
    pub added: Vec<String>,
    pub context: String,
    pub record: String,
    pub round: usize,
    pub max_rounds: usize,
    /// Something went wrong since the last step that worked.
    pub failures: usize,
    pub unchanged: usize,
    /// How often the latest step had run before.
    pub repeats: usize,
    /// The latest step opened another page, which may be the wrong one.
    pub turn: Option<Turn>,
    /// The latest step had the effect it was meant to have, for certain.
    pub is_proven: bool,
    /// What this job did, without the work before it.
    pub steps: Vec<String>,
    /// What the latest step printed, when it was a program.
    pub output: Option<String>,
    /// A picture of the present screen. Without one the round looks itself.
    pub view: Option<View>,
    /// The monitor the last look was asked for.
    pub screen: Option<Screen>,
    pub zoom: Option<View>,
    pub pictures: Vec<Picture>,
    /// An end of this job is worth an independent look.
    pub second_look: bool,
    /// Time for a busy service to recover.
    pub wait_first: Duration,
}

pub(super) struct CoreOutput {
    pub next: Result<Next>,
    /// What the core saw, in its own words.
    pub seen: String,
    pub view: Option<View>,
}

pub(super) fn run_round(mut input: CoreInput, cancel: &Cancel) -> CoreOutput {
    let given = input.view.take();
    let view = match wait(input.wait_first, cancel) {
        Ok(()) => given.map_or_else(|| look(input.screen), Ok),
        Err(error) => Err(error),
    };
    match view {
        Ok(view) => {
            let (next, seen) = match decide(&input, &view, cancel) {
                Ok((next, seen)) => (Ok(next), seen),
                Err(error) => (Err(error), String::new()),
            };
            CoreOutput {
                next,
                seen,
                view: Some(view),
            }
        }
        Err(error) => CoreOutput {
            next: Err(error),
            seen: String::new(),
            view: None,
        },
    }
}

fn wait(time: Duration, cancel: &Cancel) -> Result<()> {
    let started = Instant::now();
    loop {
        still_wanted(cancel)?;
        let left = time.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(CANCEL_CHECK));
    }
}

fn still_wanted(cancel: &Cancel) -> Result<()> {
    match cancel.load(Ordering::SeqCst) {
        true => Err(anyhow!("cancelled")),
        false => Ok(()),
    }
}

fn look(screen: Option<Screen>) -> Result<View> {
    let screen = screen.map_or_else(Screen::in_use, Ok)?;
    Eyes::new()?.look(screen).context("look at the screen")
}

fn decide(input: &CoreInput, view: &View, cancel: &Cancel) -> Result<(Next, String)> {
    trace::capture_frame("core_view", &view.jpeg, Some(&view.notes));
    let escalate = input.failures >= 1
        || input.unchanged >= 1
        || input.repeats >= GOES_IN_CIRCLES
        || input.zoom.is_some();
    let thinkers = match input.failures {
        2.. => mind::preferred("MEDIUM"),
        _ if escalate => mind::interactive("MEDIUM"),
        _ => mind::interactive("LOW"),
    };
    trace::capture_json("core_input", json!({ "situation": situation(input) }));
    let page = OnceLock::new();
    let think = |enough: &Cancel| {
        let page = page.get_or_init(|| text_in_front(|| !enough.load(Ordering::SeqCst)));
        still_wanted(enough)?;
        mind::consult(
            Value::from(parts(input, view, page.as_ref(), escalate)),
            thinkers,
            Some(core_schema::schema()),
            enough,
        )
    };
    let raw = match settle_or_think(|| quick::answer(input, view), think, cancel)? {
        Decided::Settled(next) => return Ok((next, String::new())),
        Decided::Thought(raw) => raw,
    };
    let answer: Value = serde_json::from_str(&raw).context("parse Action Core JSON")?;
    let field = |name: &str| answer[name].as_str().unwrap_or("none");
    let (state, tool) = (field("state"), field("tool"));
    trace::event!(
        "event=core_step round={} escalated={escalate} state={state} tool={tool} verify={}",
        input.round,
        answer["verify_after"].as_bool().unwrap_or(true)
    );
    trace::capture_json(
        "core_decision",
        json!({ "round": input.round, "escalated": escalate, "answer": answer }),
    );
    diary::note("core", || format!("{state} {tool} ({})", field("seen")));
    let next = decision::resolve(&answer, &input.record, cancel);
    let next = match next {
        Next::Finished(claim) if input.second_look => {
            let page = page.get().and_then(Option::as_ref);
            second_look(input, view, page, claim, cancel)
        }
        Next::Act {
            work: Work::Program(ref request),
            ..
        } => match vet::objection(input, request, cancel) {
            Some(why) => Next::Unusable(format!("run_program: {why}")),
            None => next,
        },
        next => next,
    };
    Ok((next, decision::text(&answer, "seen")))
}

enum Decided {
    /// By the judge, without a thought.
    Settled(Next),
    Thought(String),
}

/// Both start at once. What the judge is sure of ends the thinking.
fn settle_or_think(
    settle: impl FnOnce() -> Option<Next> + Send,
    think: impl FnOnce(&Cancel) -> Result<String> + Send,
    cancel: &Cancel,
) -> Result<Decided> {
    let enough = Cancel::default();
    std::thread::scope(|scope| {
        let thinking = scope.spawn(trace::carried(|| think(&enough)));
        let settling = scope.spawn(trace::carried(|| {
            let next = settle();
            enough.fetch_or(next.is_some(), Ordering::SeqCst);
            next
        }));
        while !thinking.is_finished() || !settling.is_finished() {
            enough.fetch_or(cancel.load(Ordering::SeqCst), Ordering::SeqCst);
            std::thread::sleep(DECIDED_CHECK);
        }
        let settled = settling.join().ok().flatten();
        let thought = thinking
            .join()
            .unwrap_or_else(|_| Err(anyhow!("the thinking broke off")));
        still_wanted(cancel)?;
        match settled {
            Some(next) => Ok(Decided::Settled(next)),
            None => thought.map(Decided::Thought),
        }
    })
}

/// The worker that did the job also says that it is done, so visible work gets
/// one look from someone else. Without an answer the claim stands.
fn second_look(
    input: &CoreInput,
    view: &View,
    page: Option<&PageText>,
    claim: String,
    cancel: &Cancel,
) -> Next {
    let asked = task(&input.goal, &input.added);
    let work = review::Work {
        asked: &asked,
        steps: &input.record,
        page,
        claimed: &claim,
        picture: &view.jpeg,
    };
    match review::faults(&input.judge, &work, cancel) {
        Ok(Some(faults)) => Next::Faulty(faults),
        Ok(None) => Next::Finished(claim),
        Err(error) => {
            trace::event!("event=review_failed source=core");
            crate::log_info!("[Control] no second look: {error:#}");
            Next::Finished(claim)
        }
    }
}

fn parts(input: &CoreInput, view: &View, page: Option<&PageText>, escalate: bool) -> Vec<Value> {
    let mut parts: Vec<Value> = Vec::new();
    for picture in &input.pictures {
        parts.push(json!({ "text": format!("{}:", picture.label) }));
        parts.push(mind::high_picture_part(&picture.jpeg));
    }
    parts.push(if escalate {
        mind::sharp_picture_part(&view.jpeg)
    } else {
        mind::high_picture_part(&view.jpeg)
    });
    if let Some(zoom) = &input.zoom {
        parts.push(json!({
            "text": format!("Zoomed crop from previous look call:\n{}", zoom.notes.trim_end())
        }));
        parts.push(mind::sharp_picture_part(&zoom.jpeg));
    }
    parts.push(json!({
        "text": format!(
            "{PROMPT}\n\n{}\n\nScreen notes:\n{}\n\n{}",
            situation(input),
            view.notes.trim_end(),
            page.map_or_else(
                || "Page text: none; read what the window in front says with read.".to_string(),
                |page| format!("Page text, {}", page.told(usize::MAX)),
            )
        )
    }));
    parts
}

fn situation(input: &CoreInput) -> String {
    let mut lines = vec![format!("Goal: {}", task(&input.goal, &input.added))];
    lines.push(format!("Round: {} of {}", input.round, input.max_rounds));
    if !input.context.is_empty() {
        lines.push(format!("Conversation context:\n{}", input.context));
    }
    lines.push(match input.record.as_str() {
        "" => "Tried in this task so far: nothing.".to_string(),
        record => format!("Tried in this task so far, with each report:\n{record}"),
    });
    lines.join("\n")
}

/// What the user wants. The newest words come first: they may ask for something
/// else altogether, while the work on the older ones never seems to be over.
pub(super) fn task(goal: &str, added: &[String]) -> String {
    let Some((newest, between)) = added.split_last() else {
        return goal.to_string();
    };
    let mut task = format!("{newest}\nBefore that the user asked for: {goal}");
    for words in between {
        task.push_str(&format!("\nand then for: {words}"));
    }
    task
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> CoreInput {
        CoreInput {
            judge: Judge::new(String::new()),
            goal: "the goal".to_string(),
            added: Vec::new(),
            context: String::new(),
            record: String::new(),
            round: 1,
            max_rounds: 16,
            failures: 0,
            unchanged: 0,
            repeats: 0,
            turn: None,
            is_proven: false,
            steps: Vec::new(),
            output: None,
            view: None,
            screen: None,
            zoom: None,
            pictures: Vec::new(),
            second_look: false,
            wait_first: Duration::ZERO,
        }
    }

    #[test]
    fn the_worker_reads_the_goal_what_was_added_and_every_report() {
        let words = situation(&input());
        assert!(words.starts_with("Goal: the goal\nRound: 1 of 16"));
        assert!(words.ends_with("so far: nothing."));
        let words = situation(&CoreInput {
            added: vec!["one thing more".to_string()],
            context: "what was said".to_string(),
            record: "- read => done".to_string(),
            ..input()
        });
        assert!(
            words.starts_with("Goal: one thing more\nBefore that the user asked for: the goal")
        );
        assert!(words.contains("what was said") && words.ends_with("- read => done"));
    }

    /// Thinks until someone has enough of it.
    fn endless(enough: &Cancel) -> Result<String> {
        wait(Duration::from_secs(20), enough).map(|()| "a late thought".to_string())
    }

    #[test]
    fn what_the_judge_is_sure_of_ends_the_thinking() {
        let started = Instant::now();
        let sure = || Some(Next::Finished("settled".to_string()));
        let decided = settle_or_think(sure, endless, &Cancel::default()).unwrap();
        assert!(matches!(decided, Decided::Settled(Next::Finished(_))));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn without_a_sure_judge_the_thought_counts() {
        let think = |_: &Cancel| Ok("a thought".to_string());
        let decided = settle_or_think(|| None, think, &Cancel::default()).unwrap();
        assert!(matches!(decided, Decided::Thought(thought) if thought == "a thought"));
        let fails = |_: &Cancel| Err(anyhow!("busy"));
        assert!(settle_or_think(|| None, fails, &Cancel::default()).is_err());
    }

    #[test]
    fn a_stop_ends_both_and_nothing_is_done() {
        let cancel = Cancel::default();
        let stops = || {
            cancel.store(true, Ordering::SeqCst);
            Some(Next::Finished("too late".to_string()))
        };
        assert!(settle_or_think(stops, endless, &cancel).is_err());
    }

    #[test]
    fn a_withdrawn_round_ends_without_looking_or_asking() {
        let cancel = Cancel::default();
        cancel.store(true, Ordering::SeqCst);
        let out = run_round(
            CoreInput {
                wait_first: Duration::from_secs(60),
                ..input()
            },
            &cancel,
        );
        assert!(out.next.is_err() && out.view.is_none());
    }
}
