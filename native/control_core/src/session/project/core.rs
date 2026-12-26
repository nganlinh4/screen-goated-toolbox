//! One round of the Action Core: look at the screen, think, decide.
//!
//! A strong vision model sees the picture, the named controls and the record of
//! the job, and answers with one tool call or an end. The `hands` carry it out;
//! the next round judges the effect.
//! Also audits visibility claims against viewport-only evidence.

use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};

use super::super::{mind, review};
use super::detour::Turn;
use super::quick::QuickChoice;
use super::{Next, core_schema, decision, quick, vet};
use crate::host::{Cancel, Host, HostEyes, HostRuntime, HostStage, HostTransport};
use crate::judge::Judge;
use crate::types::{PageText, Picture, RejectedTarget, Screen, View};
use crate::{diary, trace, trace_event};

const PROMPT: &str = include_str!("core_prompt.txt");
const CANCEL_CHECK: Duration = Duration::from_millis(50);
const DECIDED_CHECK: Duration = Duration::from_millis(15);
/// A step that ran this often before deserves a closer look and more thought.
const GOES_IN_CIRCLES: usize = 2;

/// Tool declaration exposed to the voice front-end.
pub fn act_tool() -> Value {
    json!({
        "name": "act",
        "description": "Ask the Action Core, which sees the screen and does everything on the \
            device: look, read, find, count, compare, explain what is there, show or mark it, \
            open, click, type, scroll, control windows and media, search the web, work with \
            files, run commands. Call it immediately for every request and every question that \
            depends on what is on the device. While a task is running, call it again with \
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
pub(crate) struct CoreInput {
    pub judge: Judge,
    pub transport: Arc<dyn HostTransport>,
    pub eyes: Arc<dyn HostEyes>,
    pub stage: Arc<dyn HostStage>,
    pub runtime: Arc<dyn HostRuntime>,
    pub goal: String,
    /// What the user said after the job had begun.
    pub added: Vec<String>,
    pub context: String,
    pub record: String,
    pub completed_fingerprints: Vec<u128>,
    pub round: usize,
    pub max_rounds: usize,
    /// Something went wrong since the last step that worked.
    pub failures: usize,
    pub unchanged: usize,
    /// How often the latest step had run before.
    pub repeats: usize,
    /// The latest step opened another page, which may be the wrong one.
    pub turn: Option<Turn>,
    pub rejected_targets: Vec<RejectedTarget>,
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
    pub was_corrected: bool,
    /// Time for a busy service to recover.
    pub wait_first: Duration,
}

pub(crate) struct CoreOutput {
    pub next: Result<Next>,
    /// What the core saw, in its own words.
    pub seen: String,
    pub view: Option<View>,
    pub rejected: Option<RejectedTarget>,
    pub pre_vet_answered: bool,
    pub changes_state: bool,
}

pub(crate) fn run_round(mut input: CoreInput, cancel: &Cancel) -> CoreOutput {
    let given = input.view.take();
    let view = match wait(input.wait_first, cancel) {
        Ok(()) => given.map_or_else(|| look(input.eyes.as_ref(), input.screen), Ok),
        Err(error) => Err(error),
    };
    match view {
        Ok(view) => {
            let (next, seen, rejected, pre_vet_answered, changes_state) =
                match decide(&input, &view, cancel) {
                    Ok((next, seen, rejected, pre_vet_answered, changes_state)) => {
                        (Ok(next), seen, rejected, pre_vet_answered, changes_state)
                    }
                    Err(error) => (Err(error), String::new(), None, false, false),
                };
            CoreOutput {
                next,
                seen,
                view: Some(view),
                rejected,
                pre_vet_answered,
                changes_state,
            }
        }
        Err(error) => CoreOutput {
            next: Err(error),
            seen: String::new(),
            view: None,
            rejected: None,
            pre_vet_answered: false,
            changes_state: false,
        },
    }
}

/// Whether a claimed `state=done` requires an independent screenshot review.
/// Keeps HEAD's rule for visible work (`second_look`). On actionless `done` over
/// a page with off-screen text, runs review only when the assistant claims
/// something about screen visibility (`claims_visible`).
pub(crate) fn should_review(
    second_look: bool,
    was_corrected: bool,
    page: Option<&PageText>,
    claims_visible: bool,
) -> bool {
    !was_corrected && (second_look || (page.is_some_and(PageText::has_offscreen) && claims_visible))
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
    if cancel.is_set() {
        Err(anyhow!("cancelled"))
    } else {
        Ok(())
    }
}

fn look(eyes: &dyn HostEyes, screen: Option<Screen>) -> Result<View> {
    let screen = screen.map_or_else(|| eyes.active_screen(), Ok)?;
    eyes.look(screen, eyes.cursor_pos())
        .context("look at the screen")
}

type DecidedCore = (Next, String, Option<RejectedTarget>, bool, bool);

fn decide(input: &CoreInput, view: &View, cancel: &Cancel) -> Result<DecidedCore> {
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
        let page = page.get_or_init(|| input.eyes.page_text(enough));
        still_wanted(enough)?;
        mind::consult(
            &input.transport,
            &input.runtime,
            Value::from(parts(input, view, page.as_ref(), escalate)),
            thinkers,
            Some(core_schema::schema()),
            enough,
        )
    };
    let raw = match settle_or_think(|| quick::answer(input, view), think, cancel)? {
        Decided::Settled(choice) => {
            let QuickChoice { next, rejected } = *choice;
            return Ok((next, String::new(), rejected, false, false));
        }
        Decided::Thought(raw) => raw,
    };
    let answer: Value = serde_json::from_str(&raw).context("parse Action Core JSON")?;
    let field = |name: &str| answer[name].as_str().unwrap_or("none");
    let (state, tool) = (field("state"), field("tool"));
    trace_event!(
        "event=core_step round={} escalated={escalate} state={state} tool={tool} verify={}",
        input.round,
        answer["verify_after"].as_bool().unwrap_or(true)
    );
    trace::capture_json(
        "core_decision",
        json!({ "round": input.round, "escalated": escalate, "answer": answer }),
    );
    diary::note("core", || format!("{state} {tool} ({})", field("seen")));
    let next = decision::resolve(
        &input.transport,
        &input.runtime,
        &input.stage,
        &answer,
        &input.completed_fingerprints,
        cancel,
    );
    let (next, pre_vet_answered, changes_state) = match next {
        Next::Finished(claim) => {
            let page_ref = page.get().and_then(Option::as_ref);
            let claims_visible = !input.was_corrected
                && !input.second_look
                && page_ref.is_some_and(PageText::has_offscreen)
                && match review::claims_screen_visibility(&input.judge, &claim, cancel) {
                    Ok(claims) => claims,
                    Err(error) => {
                        trace_event!("event=visibility_claim_failed");
                        input
                            .runtime
                            .log(&format!("[Control] no visibility claim check: {error:#}"));
                        false
                    }
                };
            let out = if should_review(
                input.second_look,
                input.was_corrected,
                page_ref,
                claims_visible,
            ) {
                second_look(input, view, page_ref, claim, cancel)
            } else {
                Next::Finished(claim)
            };
            (out, false, false)
        }
        next => {
            let vetted = vet::checked(input, &view.snapshot, next, cancel);
            (vetted.next, vetted.pre_vet_answered, vetted.changes_state)
        }
    };
    Ok((
        next,
        decision::text(&answer, "seen"),
        None,
        pre_vet_answered,
        changes_state,
    ))
}

enum Decided {
    Settled(Box<QuickChoice>),
    Thought(String),
}

/// Both start at once. What the judge is sure of ends the thinking.
fn settle_or_think(
    settle: impl FnOnce() -> Option<QuickChoice> + Send,
    think: impl FnOnce(&Cancel) -> Result<String> + Send,
    cancel: &Cancel,
) -> Result<Decided> {
    let enough = Cancel::new();
    std::thread::scope(|scope| {
        let thinking = scope.spawn(trace::carried(|| think(&enough)));
        let settling = scope.spawn(trace::carried(|| {
            let picked = settle();
            if picked.is_some() {
                enough.set();
            }
            picked
        }));
        while !thinking.is_finished() || !settling.is_finished() {
            if cancel.is_set() {
                enough.set();
            }
            std::thread::sleep(DECIDED_CHECK);
        }
        let settled = settling.join().ok().flatten();
        let thought = thinking
            .join()
            .unwrap_or_else(|_| Err(anyhow!("the thinking broke off")));
        still_wanted(cancel)?;
        match settled {
            Some(picked) => Ok(Decided::Settled(Box::new(picked))),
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
    match review::faults(
        &input.judge,
        &input.transport,
        &input.runtime,
        &work,
        cancel,
    ) {
        Ok(Some(faults)) => Next::Faulty(faults),
        Ok(None) => Next::Finished(claim),
        Err(error) => {
            trace_event!("event=review_failed source=core");
            input
                .runtime
                .log(&format!("[Control] no second look: {error:#}"));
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
    let caps = input.runtime.capabilities();
    let prompt = if caps.program_tool_notes.trim().is_empty() {
        PROMPT.replace("\n\n{{PROGRAMS}}\n\n", "\n\n")
    } else {
        let block = format!("PROGRAMS\n{}", caps.program_tool_notes.trim());
        PROMPT.replace("{{PROGRAMS}}", &block)
    };
    parts.push(json!({
        "text": format!(
            "{prompt}\n\n{}\n\nScreen notes:\n{}\n\n{}",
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

pub(crate) fn situation(input: &CoreInput) -> String {
    let mut lines = vec![format!("Goal: {}", task(&input.goal, &input.added))];
    lines.push(format!("Round: {} of {}", input.round, input.max_rounds));
    if !input.context.is_empty() {
        lines.push(format!("Conversation context:\n{}", input.context));
    }
    if !input.rejected_targets.is_empty() {
        let mut block = String::from("Rejected targets (do NOT retry these controls/coordinates):");
        for rej in &input.rejected_targets {
            let _ = write!(
                block,
                "\n- {} {:?} (owner={:?}, mark={:?}, point={:?}, from={:?}, dest={:?}): {}",
                rej.resolved_kind,
                rej.resolved_name,
                rej.owner,
                rej.mark,
                rej.model_point,
                rej.from_url,
                rej.dest_url,
                rej.reason
            );
        }
        lines.push(block);
    }
    lines.push(match input.record.as_str() {
        "" => "Tried in this task so far: nothing.".to_string(),
        record => format!("Tried in this task so far, with each report:\n{record}"),
    });
    lines.join("\n")
}

/// What the user wants. The newest words come first: they may ask for something
/// else altogether, while the work on the older ones never seems to be over.
pub(crate) fn task(goal: &str, added: &[String]) -> String {
    let Some((newest, between)) = added.split_last() else {
        return goal.to_string();
    };
    let mut out = format!("{newest}\nBefore that the user asked for: {goal}");
    for words in between {
        out.push_str(&format!("\nand then for: {words}"));
    }
    out
}

pub(crate) struct CoreHostDeps {
    pub transport: Arc<dyn HostTransport>,
    pub eyes: Arc<dyn HostEyes>,
    pub stage: Arc<dyn HostStage>,
    pub runtime: Arc<dyn HostRuntime>,
}

pub(crate) fn build_input_host(host: &Host) -> CoreHostDeps {
    CoreHostDeps {
        transport: Arc::clone(&host.transport),
        eyes: Arc::clone(&host.eyes),
        stage: Arc::clone(&host.stage),
        runtime: Arc::clone(&host.runtime),
    }
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;
