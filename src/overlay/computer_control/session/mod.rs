//! One conversation: the user's voice and typing in, speech, actions and
//! drawings out, over one connection to one model.
//!
//! ```text
//!  ear ──voice──►┐                         ┌──► mouth, words beside the orb
//!  lookout ─────►│ talk ◄──► live model ──►│──► hands (do, look) ──► report
//!  typing ──────►┘                         └──► stage (show)
//!  a voice, Escape or the mouse stop the hands at once, without the model
//! ```

mod ear;
mod errand;
mod lookout;
mod meaning;
mod memory;
mod microphone;
mod mind;
mod mouth;
mod project;
mod reflex;
#[cfg(test)]
mod rehearsal;
mod requests;
mod review;
mod search;
mod stall;
mod talk;
mod watch;
mod wire;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};

use super::eyes::Screen;
use super::hands::LastShown;
use super::{notice, stage};
use crate::api::gemini_live::ready_session::{ConnectedLiveSocket, OpenOptions, ReadyLiveSession};
use crate::api::gemini_live::setup_failure::live_failure_is_transient;
use crate::win_raii::lock_unpoisoned;
use talk::{Ending, Talk};

/// Longer texts belong in a file, not in a command.
pub(super) const MOST_COMMAND_CHARS: usize = 4_000;
const RECONNECT_WAITS_MS: [u64; 5] = [0, 400, 1_200, 3_000, 6_000];
/// How long one wait for the network may delay everything else.
const LISTEN_FOR: Duration = Duration::from_millis(8);

/// What reaches the conversation from outside it.
pub(super) enum Note {
    Typed(String),
    /// Something the model should know: a pressed choice, a finished timer.
    Event(String),
    StopActing,
    SwitchVoice,
    SwitchEar,
}

static INBOX: Mutex<Option<Sender<Note>>> = Mutex::new(None);
/// The picture the model saw last, shared by the hands and the stage.
static SHOWN: LazyLock<LastShown> = LazyLock::new(LastShown::default);

fn send(note: Note) {
    if let Some(inbox) = lock_unpoisoned(&INBOX).as_ref() {
        let _ = inbox.send(note);
    }
}

pub(super) fn submit_typed(text: &str) {
    let text = text.trim();
    if text.chars().count() > MOST_COMMAND_CHARS {
        notice::command_too_long(MOST_COMMAND_CHARS);
    } else if !text.is_empty() {
        send(Note::Typed(text.to_string()));
    }
}

pub(super) fn tell(what: &str) {
    send(Note::Event(what.to_string()));
}

pub(super) fn stop_acting() {
    send(Note::StopActing);
}

pub(super) fn toggle_voice() {
    send(Note::SwitchVoice);
}

pub(super) fn toggle_ear() {
    send(Note::SwitchEar);
}

/// The monitor the model's coordinates belong to.
pub(super) fn shown_screen() -> Option<Screen> {
    lock_unpoisoned(&SHOWN).as_ref().map(|shown| shown.screen)
}

/// Look up an indexed control `#id` from the latest snapshot shown to the model.
pub(super) fn shown_control(id: u32) -> Option<super::eyes::ControlSummary> {
    lock_unpoisoned(&SHOWN)
        .as_ref()?
        .controls
        .iter()
        .find(|ctrl| ctrl.id == id)
        .cloned()
}

pub(in crate::overlay::computer_control) fn api_key() -> Result<String> {
    let configured = read_config(|config| config.gemini_api_key.clone());
    let key = crate::api::provider_credentials::resolve("GEMINI_API_KEY", &configured);
    if key.is_empty() {
        bail!(crate::api::gemini_live::setup_failure::NO_API_KEY);
    }
    Ok(key)
}

pub(super) fn groq_api_key() -> String {
    let configured = read_config(|config| config.api_key.clone());
    crate::api::provider_credentials::resolve("GROQ_API_KEY", &configured)
}

fn read_config<T>(read: impl FnOnce(&crate::config::Config) -> T) -> T {
    read(&lock_unpoisoned(&crate::APP).config)
}

/// Talk until `stop`. An error means the session cannot go on.
pub(super) fn run(key: &str, stop: &Arc<AtomicBool>) -> Result<()> {
    run_with(key, stop, &ear::Microphone::start(Arc::clone(stop)))
}

fn run_with(key: &str, stop: &Arc<AtomicBool>, microphone: &ear::Microphone) -> Result<()> {
    let (sender, notes) = channel();
    *lock_unpoisoned(&INBOX) = Some(sender);
    *lock_unpoisoned(&SHOWN) = None;
    let result = super::trace::session(|| converse(key, stop, microphone, &notes));
    *lock_unpoisoned(&INBOX) = None;
    stage::clear();
    stage::job(None);
    stage::hush(0);
    result
}

fn converse(
    key: &str,
    stop: &AtomicBool,
    microphone: &ear::Microphone,
    notes: &Receiver<Note>,
) -> Result<()> {
    let voice = read_config(|config| config.tts_voice.trim().to_string());
    let mut talk = Talk::new(key, Arc::clone(&SHOWN));
    while !stop.load(Ordering::SeqCst) {
        let Some(mut live) = connect(key, &voice, &mut talk, stop)? else {
            break;
        };
        match talk.go_on(&mut live, microphone, notes, stop) {
            Ok(Ending::Stopped) => {
                let _ = live.close();
                break;
            }
            Ok(Ending::Reconnect) => {
                let _ = live.close();
            }
            Err(error) if live_failure_is_transient(&error) => {
                crate::log_info!("[Control] connection lost, resuming: {error:#}");
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Connect, or give up with the last error. `None` when stopped meanwhile.
fn connect(
    key: &str,
    voice: &str,
    talk: &mut Talk,
    stop: &AtomicBool,
) -> Result<Option<ReadyLiveSession>> {
    let stopped = || stop.load(Ordering::SeqCst);
    let mut last_error = None;
    for wait in RECONNECT_WAITS_MS {
        for _ in 0..wait / 50 {
            if stopped() {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let options = OpenOptions {
            active_read_timeout: LISTEN_FOR,
            ..OpenOptions::default()
        };
        let started = std::time::Instant::now();
        let attempt = ConnectedLiveSocket::connect_cancellable(key, &stopped).and_then(|socket| {
            socket.activate_with(wire::setup(voice, talk.resume_handle()), options, stopped)
        });
        match attempt {
            Ok(live) => {
                crate::log_info!(
                    "[Control] connected in {} ms",
                    started.elapsed().as_millis()
                );
                return Ok(Some(live));
            }
            Err(_) if stopped() => return Ok(None),
            Err(error) if live_failure_is_transient(&error) => {
                crate::log_info!("[Control] connecting failed: {error:#}");
                last_error = Some(error);
            }
            // An expired resumption handle is refused: start afresh once.
            Err(error) if talk.forget_handle() => {
                crate::log_info!("[Control] could not resume: {error:#}");
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("could not connect")))
}

/// One monitor in a single shade, for tests that never look at a real one.
#[cfg(test)]
fn sample_view(shade: u8) -> super::eyes::View {
    let area = super::eyes::Area {
        left: 0,
        top: 0,
        width: 1920,
        height: 1080,
    };
    super::eyes::View {
        screen: Screen {
            area,
            number: 1,
            count: 1,
        },
        front: None,
        jpeg: vec![1, 2, 3],
        notes: "Open windows: \"Paint\"\n".to_string(),
        glance: vec![shade; (Screen::GLANCE.0 * Screen::GLANCE.1) as usize],
        snapshot: Default::default(),
    }
}
