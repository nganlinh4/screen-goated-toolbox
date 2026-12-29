//! What the assistant writes and draws on the screen, around the orb.
//!
//! ```text
//!  model: show ──► items (checked) ──► artist ──► placing: where is it?
//!                                        ▲ │
//!  hands: mark ──────────────────────────┘ ├──► ties: follow it every moment
//!                                          └──► painter: sketches, shape by shape
//!  artist, ties, painter, session ──► board (notes it) ──► page: draw, move, hide
//!  page: ready ──► board: all of it again
//!  page: buttons ──► pressed ──► session
//! ```

mod artist;
mod board;
mod commands;
mod painter;
mod windows_place;
mod windows_ties;

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};
use sgt_control_core::stage_shared::{
    self, Framed, build_mark_batch, build_note_request, build_pictures_request, is_drawn,
    script_json, text_request,
};
use sgt_control_core::trace;

use super::{eyes, orb, session};
use crate::win_raii::lock_unpoisoned;
use artist::{Claim, Order, Reply};
pub(super) use board::{begin_command, end_commands, finish_command, replay, text_only};

static JOB: Mutex<Option<String>> = Mutex::new(None);

const SHOW_REPLY_WITHIN: Duration = Duration::from_millis(4500);
/// Once every place is known, drawing takes no longer than this.
const DRAWN_WITHIN: Duration = Duration::from_millis(1500);

/// Draw what the model asked for and return the resolved screen bounds.
pub(super) fn show(args: &Value) -> Result<Value, String> {
    let parsed = stage_shared::parse(args)?;
    let had_items = !parsed.items.is_empty();
    let report = draw(parsed);
    if had_items && trace::is_capturing() {
        trace::spawn(move || {
            std::thread::sleep(Duration::from_millis(850));
            if let Ok(screen) = session::shown_screen().map_or_else(eyes::screen_in_use, Ok)
                && let Ok(jpeg) = trace::timed("after_show", || eyes::screen_picture(screen))
            {
                trace::capture_frame("after_show", &jpeg, None);
            }
        });
    }
    Ok(report)
}

fn draw(request: stage_shared::Request) -> Value {
    let (sender, answer) = sync_channel(1);
    let claim = Claim::default();
    let reply = Reply {
        sender,
        claim: claim.clone(),
    };
    artist::order(Order::Show(request, Some(reply)));
    let report = report(&answer, &claim, SHOW_REPLY_WITHIN, DRAWN_WITHIN);
    sgt_control_core::trace_event!("event=show_placed status={}", trace::status(&report));
    trace::capture_json("show_placed", report.clone());
    report
}

fn report(answer: &Receiver<Value>, claim: &Claim, places: Duration, drawn: Duration) -> Value {
    if let Ok(report) = answer.recv_timeout(places) {
        return report;
    }
    if claim.take() {
        return json!({
            "status": "problem",
            "problem": "Nothing was drawn: the places on the screen were not found in time.",
        });
    }
    answer.recv_timeout(drawn).unwrap_or_else(|_| {
        json!({
            "status": "unverified",
            "problem": "The drawings were begun, but it is not known whether they are on the \
                        screen. Look before you rely on them.",
        })
    })
}

/// Mark every one of `things`, and return how many are marked.
pub(in crate::overlay::computer_control) fn mark_things(
    things: Vec<(eyes::Area, String)>,
    look: &Value,
) -> Result<usize, String> {
    let (request, stale_ids) = build_mark_batch(things, look)?;
    let asked = request.items.len();
    for id in stale_ids {
        board::remove(&id);
    }
    is_drawn(&draw(request))
        .map(|()| asked)
        .map_err(|error| error.to_string())
}

/// Lay pictures side by side in front of everything else.
pub(in crate::overlay::computer_control) fn pictures(all: &[Framed]) -> Result<()> {
    is_drawn(&draw(build_pictures_request(all)))
}

/// Put a text or a table before the user, as long as it may be.
pub(in crate::overlay::computer_control) fn note(words: &str) -> Result<Value> {
    is_drawn(&draw(build_note_request(words)?))?;
    Ok("It is on the screen of the user.".into())
}

pub(super) fn result(text: &str) {
    artist::order(Order::Show(text_request("gathered-result", text), None));
}

pub(super) fn mark(area: eyes::Area, seconds: f64) {
    artist::order(Order::Mark(area, seconds));
}

pub(super) fn clear() {
    board::clear();
    artist::order(Order::Clear);
}

pub(super) fn clear_marks() {
    board::clear_marks();
    artist::order(Order::ClearMarks);
}

pub(in crate::overlay::computer_control) fn active_summary() -> Option<String> {
    board::summary()
}

pub(super) fn job(name: Option<&str>) {
    *lock_unpoisoned(&JOB) = name.map(str::to_string);
    write_job(name);
}

pub(super) fn job_count(count: Option<&str>) {
    let name = lock_unpoisoned(&JOB).clone();
    let words: Vec<&str> = name.as_deref().into_iter().chain(count).collect();
    write_job((!words.is_empty()).then(|| words.join(" ")).as_deref());
}

fn write_job(words: Option<&str>) {
    board::set_job(format!("Stage.job({});", script_json(&words.into())));
}

pub(super) fn watching(on: bool) {
    let text = on.then(|| super::notice::words().watching);
    board::set_watching(format!("Stage.watching({});", script_json(&text.into())));
}

pub(super) fn say(words: &str) {
    board::set_words(format!("Stage.say({},false);", script_json(&words.into())));
}

pub(super) fn heard(words: &str) {
    board::set_words(format!("Stage.say({},true);", script_json(&words.into())));
}

pub(super) fn hush(milliseconds: u32) {
    board::hush(milliseconds);
}

pub(super) fn switches(voice_on: bool, ear_on: bool) {
    let words = super::notice::words();
    let resting = script_json(&words.resting.into());
    let stop = script_json(&words.stop_task.into());
    let end = script_json(&words.end_session.into());
    board::set_controls(format!(
        "Stage.resting({resting});Stage.switches({voice_on},{ear_on});Stage.labels({stop},{end});"
    ));
}

fn run(script: &str) {
    orb::post_orb_script(format!("if(typeof Stage!=='undefined'){{{script}}}"));
}

pub(super) fn pressed(kind: &str, message: &Value) {
    let id = message.get("id").and_then(Value::as_str).unwrap_or("");
    match kind {
        "stop" => session::stop_acting(),
        "endSession" => super::stop_overlay(),
        "voice" => session::toggle_voice(),
        "ear" => session::toggle_ear(),
        "askTyping" => orb::post_orb_script("window.cc.openCmd();".to_string()),
        "choice" => {
            board::forget(id);
            let name = message.get("name").and_then(Value::as_str).unwrap_or("");
            session::tell(&format!(
                "The user pressed {name:?} on your choices {id:?}."
            ));
        }
        "timer" => {
            board::forget(id);
            session::tell(&format!("Your timer {id:?} is over."));
        }
        "say" => {
            let words = message.get("words").and_then(Value::as_str).unwrap_or("");
            session::tell(&format!(
                "The user pressed {words:?} in your sketch {id:?}."
            ));
        }
        "closed" => {
            board::forget(id);
            painter::put_away(id);
        }
        "undrawn" => {
            crate::log_info!("[Control] the page could not draw {id:?}: {message}");
            board::forget(id);
            painter::put_away(id);
            session::tell(&format!("Your drawing {id:?} could not be drawn."));
        }
        other => crate::log_info!("[Control] unknown message from the page: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(20);

    #[test]
    fn show_reports_what_the_artist_says() {
        let (sender, answer) = sync_channel(1);
        sender.send(json!({ "status": "done" })).unwrap();
        let report = report(&answer, &Claim::default(), SOON, SOON);
        assert_eq!(report["status"], "done");
    }

    #[test]
    fn without_a_report_nothing_is_claimed_to_be_drawn() {
        let (_sender, answer) = sync_channel(1);
        let claim = Claim::default();
        assert_eq!(report(&answer, &claim, SOON, SOON)["status"], "problem");
        assert!(!claim.take());

        let claim = Claim::default();
        assert!(claim.take());
        assert_eq!(report(&answer, &claim, SOON, SOON)["status"], "unverified");
    }
}
