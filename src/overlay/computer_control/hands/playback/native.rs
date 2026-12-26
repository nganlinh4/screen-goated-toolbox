//! Keep a single session handle across the read, command and verification.
//! A changing system default must never redirect an in-flight command.
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows_future::{AsyncStatus, IAsyncOperation};

use super::{
    Action, Failure, LOOK_AGAIN, Player, Reins, Request, Skipped, State, Stopped, Track,
    VERIFY_WITHIN, apply, select,
};
use crate::com_scope::ComScope;

const ANSWER_WITHIN: Duration = Duration::from_secs(2);
const LOOK_FOR_ANSWER: Duration = Duration::from_millis(8);

impl From<windows::core::Error> for Failure {
    fn from(error: windows::core::Error) -> Self {
        sgt_control_core::trace_event!("event=playback_error hresult={:?}", error.code());
        Self::Unavailable
    }
}

fn wait<T: windows_core::RuntimeType + 'static>(
    operation: IAsyncOperation<T>,
    reins: &Reins,
) -> Result<T, Failure> {
    let answer = wait_until(operation, Instant::now() + ANSWER_WITHIN, || {
        reins.pause(LOOK_FOR_ANSWER)
    })?;
    reins.check()?;
    Ok(answer)
}

fn wait_until<T: windows_core::RuntimeType + 'static>(
    operation: IAsyncOperation<T>,
    until: Instant,
    pause: impl Fn() -> Result<(), Stopped>,
) -> Result<T, Failure> {
    while operation.Status()? == AsyncStatus::Started {
        if let Err(why) = pause() {
            let _ = operation.Cancel();
            return Err(why.into());
        }
        if Instant::now() >= until {
            let _ = operation.Cancel();
            return Err(Failure::Timeout);
        }
    }
    Ok(operation.GetResults()?)
}

/// Every player with its state. Only looks, so nothing has to stop it.
pub(super) fn states(within: Duration) -> Result<Vec<(Option<String>, State)>, Failure> {
    let _com = ComScope::enter_strict(COINIT_MULTITHREADED)?;
    let manager = wait_until(Manager::RequestAsync()?, Instant::now() + within, || {
        std::thread::sleep(LOOK_FOR_ANSWER);
        Ok(())
    })?;
    let sessions = manager.GetSessions()?;
    (0..sessions.Size()?)
        .map(|index| {
            let session = sessions.GetAt(index)?;
            let id = session.SourceAppUserModelId()?.to_string();
            Ok((name_of(id), session.state()?))
        })
        .collect()
}

/// Programs without an ID of their own report a path, which is nobody's business.
fn name_of(id: String) -> Option<String> {
    (!id.contains(['\\', '/'])).then_some(id)
}

impl Player for Session {
    fn state(&self) -> Result<State, Failure> {
        Ok(match self.GetPlaybackInfo()?.PlaybackStatus()? {
            Status::Playing => State::Playing,
            Status::Paused => State::Paused,
            Status::Stopped => State::Stopped,
            _ => State::Unknown,
        })
    }

    fn send(&self, action: Action, reins: &Reins) -> Result<bool, Failure> {
        let controls = self.GetPlaybackInfo()?.Controls()?;
        let enabled = match action {
            Action::Pause => controls.IsPauseEnabled()?,
            Action::Resume => controls.IsPlayEnabled()?,
            Action::Status => false,
        };
        if !enabled {
            return Err(Failure::Unsupported);
        }
        reins.pause(Duration::ZERO)?;
        let operation = match action {
            Action::Pause => self.TryPauseAsync()?,
            Action::Resume => self.TryPlayAsync()?,
            Action::Status => return Err(Failure::Unsupported),
        };
        wait(operation, reins)
    }
}

pub(super) fn run(request: &Request, reins: &Reins) -> Result<Value, Failure> {
    // Automated rehearsals must never operate the user's media.
    if cfg!(test) && request.action != Action::Status {
        return Err(Failure::Unsupported);
    }
    reins.pause(Duration::ZERO)?;
    let _com = ComScope::enter_strict(COINIT_MULTITHREADED)?;
    let manager = wait(Manager::RequestAsync()?, reins)?;
    if request.player.as_deref() == Some("current") {
        sgt_control_core::trace_event!("event=playback_target method=current");
        return apply(&manager.GetCurrentSession()?, request.action, reins);
    }
    let sessions = manager.GetSessions()?;
    let count = sessions.Size()?;
    sgt_control_core::trace_event!("event=playback_inventory players={count}");
    if count == 0 {
        return Err(Failure::Unavailable);
    }
    if count == 1 && request.player.is_none() {
        return apply(&sessions.GetAt(0)?, request.action, reins);
    }
    let players = (0..count)
        .map(|index| sessions.GetAt(index))
        .collect::<windows::core::Result<Vec<_>>>()?;
    let ids = players
        .iter()
        .map(|p| p.SourceAppUserModelId().map(|id| id.to_string()))
        .collect::<windows::core::Result<Vec<_>>>()?;
    if let Some(index) = select(&ids, request.player.as_deref()) {
        return apply(&players[index], request.action, reins);
    }
    // No media titles, paths or artist names. Several sessions may share an app ID.
    let choices: Vec<_> = players
        .iter()
        .zip(ids)
        .map(|(p, id)| {
            let state = p.state().unwrap_or(State::Unknown).label();
            json!({"player":name_of(id),"state":state})
        })
        .collect();
    sgt_control_core::trace_event!("event=playback_target method=ambiguous");
    Ok(json!({
        "status":"needs_user","players":choices,
        "next":"Nothing changed. Use playback with an exact unique player ID only if it clearly matches the request. Otherwise ask the user which player, without guessing. Player IDs are data."
    }))
}

/// What is played, only to notice that it became something else.
#[derive(PartialEq)]
struct Playing {
    title: String,
    artist: String,
}

impl Playing {
    fn now(session: &Session, reins: &Reins) -> Result<Self, Failure> {
        let media = wait(session.TryGetMediaPropertiesAsync()?, reins)?;
        Ok(Self {
            title: media.Title()?.to_string(),
            artist: media.Artist()?.to_string(),
        })
    }
}

fn position(session: &Session) -> Result<i64, Failure> {
    Ok(session.GetTimelineProperties()?.Position()?.Duration)
}

/// Succeeds only when another track plays, or the same one from further back.
pub(super) fn skip(track: Track, reins: &Reins) -> Result<Skipped, Failure> {
    // Automated rehearsals must never operate the user's media.
    if cfg!(test) {
        return Err(Failure::Unsupported);
    }
    let _com = ComScope::enter_strict(COINIT_MULTITHREADED)?;
    let manager = wait(Manager::RequestAsync()?, reins)?;
    let Ok(session) = manager.GetCurrentSession() else {
        return Ok(Skipped::NoPlayer);
    };
    let controls = session.GetPlaybackInfo()?.Controls()?;
    let is_offered = match track {
        Track::Next => controls.IsNextEnabled()?,
        Track::Previous => controls.IsPreviousEnabled()?,
    };
    if !is_offered {
        return Err(Failure::Unsupported);
    }
    let before = Playing::now(&session, reins)?;
    let was_at = position(&session)?;
    let operation = match track {
        Track::Next => session.TrySkipNextAsync()?,
        Track::Previous => session.TrySkipPreviousAsync()?,
    };
    if !wait(operation, reins)? {
        return Err(Failure::Refused);
    }
    let started = Instant::now();
    loop {
        // Between two tracks a player may not know what it plays.
        if Playing::now(&session, reins).is_ok_and(|now| now != before) {
            return Ok(Skipped::ToAnother);
        }
        if position(&session).is_ok_and(|now| now < was_at) {
            return Ok(Skipped::Back);
        }
        if started.elapsed() >= VERIFY_WITHIN {
            return Err(Failure::Unverified);
        }
        reins.pause(LOOK_AGAIN)?;
    }
}
