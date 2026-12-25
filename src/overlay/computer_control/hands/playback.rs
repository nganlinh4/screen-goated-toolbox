//! Read and set the state of one Windows media session. The player may be in
//! the background. Never use a toggle, bring it forward or inject keystrokes.

mod native;

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_MEDIA_NEXT_TRACK, VK_MEDIA_PREV_TRACK};

use super::reins::{Reins, Stopped};
use super::{Trouble, answer, input};
use crate::overlay::computer_control::trace;

const VERIFY_WITHIN: Duration = Duration::from_millis(1500);
const LOOK_AGAIN: Duration = Duration::from_millis(35);
/// A look at the screen never waits longer than this for the players.
const NOTED_WITHIN: Duration = Duration::from_millis(150);
const MOST_NOTED: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Track {
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Status,
    Pause,
    Resume,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) struct Request {
    action: Action,
    player: Option<String>,
}

pub(in crate::overlay::computer_control) fn direct(action: &str) -> Option<Request> {
    let action = match action {
        "pause" => Action::Pause,
        "resume" => Action::Resume,
        "status" => Action::Status,
        _ => return None,
    };
    Some(Request {
        action,
        player: Some("current".to_string()),
    })
}

pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Request, String> {
    let action = match args["action"].as_str() {
        Some("pause") => Action::Pause,
        Some("resume") => Action::Resume,
        Some("status") => Action::Status,
        _ => return Err("playback needs action pause, resume or status".into()),
    };
    let player = match args.get("player") {
        None => None,
        Some(Value::String(id)) if !id.trim().is_empty() => Some(id.trim().to_string()),
        _ => return Err("omit player or supply a valid player ID".into()),
    };
    Ok(Request { action, player })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Playing,
    Paused,
    Stopped,
    Unknown,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug)]
enum Failure {
    Cancelled(Stopped),
    Unavailable,
    Timeout,
    Unsupported,
    Refused,
    Unverified,
}

impl From<Stopped> for Failure {
    fn from(why: Stopped) -> Self {
        Self::Cancelled(why)
    }
}

impl Failure {
    fn report(self) -> Value {
        let (reason, message) = match self {
            Self::Cancelled(why) => {
                trace::event!("event=playback_cancelled reason={why:?}");
                return answer(0, 1, &[], Some(&Trouble::Stopped(why)));
            }
            Self::Unavailable => (
                "unavailable",
                "Windows could not access this media session.",
            ),
            Self::Timeout => (
                "timeout",
                "Windows did not answer in time. The playback state is unconfirmed.",
            ),
            Self::Unsupported => (
                "unsupported",
                "This player does not expose the requested control.",
            ),
            Self::Refused => ("refused", "The player refused the request."),
            Self::Unverified => (
                "unverified",
                "Windows did not confirm the requested playback state.",
            ),
        };
        trace::event!("event=playback_failed reason={reason}");
        json!({"status":"problem","problem":message,"next":"Report the limitation. Do not toggle playback or claim success."})
    }
}

/// What the players that report to Windows are doing, for the screen notes. The
/// picture cannot tell: a scene that stands still looks like a pause.
pub(in crate::overlay::computer_control) fn summary() -> Option<String> {
    describe(&native::states(NOTED_WITHIN).ok()?)
}

fn describe(players: &[(Option<String>, State)]) -> Option<String> {
    let described: Vec<String> = players
        .iter()
        .take(MOST_NOTED)
        .map(|(id, state)| {
            let name = id
                .as_ref()
                .map_or_else(|| "a player without an ID".into(), |id| format!("{id:?}"));
            format!("{name} is {}", state.label())
        })
        .collect();
    (!described.is_empty()).then(|| described.join("; "))
}

/// What skipping came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Skipped {
    /// None that reports to Windows.
    NoPlayer,
    ToAnother,
    Back,
}

trait Player {
    fn state(&self) -> Result<State, Failure>;
    fn send(&self, action: Action, reins: &Reins) -> Result<bool, Failure>;
}

/// An explicit player ID remains binding even if the other players disappear.
fn select(ids: &[String], wanted: Option<&str>) -> Option<usize> {
    match wanted {
        None => (ids.len() == 1).then_some(0),
        Some(id) => {
            let mut matching = ids
                .iter()
                .enumerate()
                .filter(|(_, name)| name.as_str() == id);
            let (index, _) = matching.next()?;
            matching.next().is_none().then_some(index)
        }
    }
}

fn apply(player: &impl Player, action: Action, reins: &Reins) -> Result<Value, Failure> {
    reins.pause(Duration::ZERO)?;
    let before = player.state()?;
    trace::event!(
        "event=playback_state action={action:?} before={}",
        before.label()
    );
    let desired = match action {
        Action::Status => before,
        Action::Pause if before == State::Stopped => State::Stopped,
        Action::Pause => State::Paused,
        Action::Resume => State::Playing,
    };
    if before == State::Unknown {
        return Err(Failure::Unverified);
    }
    let changed = before != desired;
    if changed {
        if !player.send(action, reins)? {
            return Err(Failure::Refused);
        }
        let started = Instant::now();
        loop {
            reins.check()?;
            if player.state()? == desired {
                break;
            }
            if started.elapsed() >= VERIFY_WITHIN {
                return Err(Failure::Unverified);
            }
            reins.pause(LOOK_AGAIN)?;
        }
    }
    let state = desired.label();
    trace::event!("event=playback_verified state={state} changed={changed}");
    let note = format!("Windows reports playback is {state}.");
    let mut result = answer(1, 1, &[note], None);
    result["state"] = state.into();
    result["changed"] = changed.into();
    result["next"] =
        "Use this verified state. Do not press keys, click or repeat this operation.".into();
    Ok(result)
}

pub(super) fn execute(request: &Request, reins: &Reins) -> Value {
    let started = Instant::now();
    let report = native::run(request, reins).unwrap_or_else(Failure::report);
    trace::event!(
        "event=playback_end action={:?} status={} duration_ms={}",
        request.action,
        trace::status(&report),
        started.elapsed().as_millis()
    );
    report
}

/// Skip in the player that Windows calls the current one, and see whether it
/// did. A player that does not report to Windows only knows the media key.
pub(super) fn skip(track: Track, reins: &Reins) -> Value {
    let skipped = match native::skip(track, reins) {
        Ok(skipped) => skipped,
        Err(failure) => return failure.report(),
    };
    trace::event!("event=playback_skip track={track:?} outcome={skipped:?}");
    let note = match skipped {
        Skipped::NoPlayer => return press_media_key(track, reins),
        Skipped::ToAnother => "The player plays another track now.",
        Skipped::Back => {
            "The player went back to an earlier place, most likely the start of the same track."
        }
    };
    json!({ "status": "done", "note": note })
}

fn press_media_key(track: Track, reins: &Reins) -> Value {
    let key = match track {
        Track::Next => VK_MEDIA_NEXT_TRACK,
        Track::Previous => VK_MEDIA_PREV_TRACK,
    };
    match input::press_chords(&[vec![key]], reins) {
        Ok(()) => json!({
            "status": "unverified",
            "problem": "No player reports to Windows. The media key was pressed instead, and \
                nothing tells whether it did anything.",
        }),
        Err(trouble) => answer(0, 1, &[], Some(&trouble)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_player_is_noted_with_its_state() {
        assert_eq!(describe(&[]), None);
        let players = [
            (Some("Music".to_string()), State::Playing),
            (None, State::Paused),
        ];
        assert_eq!(
            describe(&players).unwrap(),
            "\"Music\" is playing; a player without an ID is paused"
        );
    }
}
