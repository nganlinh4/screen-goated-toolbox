//! Starting and ending a session, and what the orb shows meanwhile.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};

use sgt_control_core::key::Direction;
use sgt_control_core::session::{DEFAULT_MAX_COMMAND_CHARS, SessionHandle};
use sgt_control_core::steps::Action;
use sgt_control_core::trace;
use sgt_control_core::types::{ControlSummary, Screen, Stopped};

use super::SessionMode;
use super::orb_audio::WindowsHostOrbAudio;
use super::runtime::{begin_capture_session, google_api_key};
use crate::overlay::computer_control::{grounder, notice, orb, stage};
use crate::win_raii::lock_unpoisoned;

/// How long the orb stays red before it leaves after a failure.
const FAILURE_HOLD: Duration = Duration::from_millis(1800);
const LEVEL_EVERY: Duration = Duration::from_millis(80);
/// The hands stop between two motions, which takes far less than this.
const LET_GO_WITHIN: Duration = Duration::from_secs(2);

type OrbState = (&'static str, Option<&'static str>);
static LAST: Mutex<OrbState> = Mutex::new(("", None));
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The running session's own stop signal. Each session gets a fresh one, so a
/// stop stays set for the one that is ending when the next has started. The
/// lock also orders starting against stopping.
static STOP: LazyLock<Mutex<Arc<AtomicBool>>> = LazyLock::new(Mutex::default);
static SESSION: LazyLock<Mutex<Option<ActiveSession>>> = LazyLock::new(Mutex::default);

struct ActiveSession {
    handle: Arc<SessionHandle>,
    orb_audio: Arc<WindowsHostOrbAudio>,
}

pub fn is_active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Start a session; does nothing while one is running.
pub fn show_overlay() {
    start(SessionMode::Voice);
}

pub fn show_text_only() {
    start(SessionMode::TextOnly);
}

pub fn show_gui_only() {
    start(SessionMode::GuiOnly);
}

fn start(mode: SessionMode) {
    let mut current = lock_unpoisoned(&STOP);
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Err(error) = google_api_key() {
        ACTIVE.store(false, Ordering::SeqCst);
        notice::session_failed(&error);
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    *current = Arc::clone(&stop);
    drop(current);
    *lock_unpoisoned(&LAST) = ("", None);
    grounder::warm_up_async();

    let voice = super::runtime::read_config(|config| config.tts_voice.trim().to_string());
    let inputs = mode.inputs(voice);
    stage::text_only(mode != SessionMode::Voice, mode == SessionMode::GuiOnly);
    thinking();
    let built = super::build_host(Arc::clone(&stop), mode);
    let capture_guard = begin_capture_session();
    let handle = Arc::new(SessionHandle::start(built.host, inputs));
    *lock_unpoisoned(&SESSION) = Some(ActiveSession {
        handle: Arc::clone(&handle),
        orb_audio: Arc::clone(&built.orb_audio),
    });
    {
        let current = lock_unpoisoned(&STOP);
        if !current.load(Ordering::SeqCst) {
            orb::show_orb();
        }
    }

    std::thread::spawn(move || {
        let result = run_to_the_end(&stop, || {
            while !stop.load(Ordering::SeqCst) && handle.is_running() {
                std::thread::sleep(Duration::from_millis(25));
            }
            handle.stop();
            stop.store(true, Ordering::SeqCst);
            handle.join();
            Ok(())
        });
        built.orb_audio.wait_for_microphone();
        drop(capture_guard);
        wait_for_the_hands();
        // Before the next session can warm it up.
        grounder::session_ended();
        {
            let mut active = lock_unpoisoned(&SESSION);
            if active
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(&s.handle, &handle))
            {
                *active = None;
            }
        }
        stage::clear();
        stage::job(None);
        stage::hush(0);
        let failed = result.is_err() || handle.failed();
        stage::end_commands(failed);
        if let Err(error) = result {
            crate::log_info!("[Control] session ended: {error:#}");
            notice::session_failed(&error);
        }
        if failed {
            set_error();
        }
        release(&stop, failed);
    });
}

/// Run a session. However it ends, whatever still works for it learns so from
/// `stop`, such as the microphone.
fn run_to_the_end(stop: &AtomicBool, session: impl FnOnce() -> Result<()>) -> Result<()> {
    let result = catch_unwind(AssertUnwindSafe(session));
    stop.store(true, Ordering::SeqCst);
    result.unwrap_or_else(|_| Err(anyhow!("the session stopped unexpectedly")))
}

fn wait_for_the_hands() {
    let started = Instant::now();
    while orb::hands_at_work() && started.elapsed() < LET_GO_WITHIN {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn release(stop: &Arc<AtomicBool>, failed: bool) {
    if failed {
        ACTIVE.store(false, Ordering::SeqCst);
        std::thread::sleep(FAILURE_HOLD);
    }
    let current = lock_unpoisoned(&STOP);
    if Arc::ptr_eq(&current, stop) {
        orb::hide_orb();
        ACTIVE.store(false, Ordering::SeqCst);
    }
}

pub fn stop_overlay() {
    lock_unpoisoned(&STOP).store(true, Ordering::SeqCst);
    if let Some(session) = lock_unpoisoned(&SESSION).as_ref() {
        session.handle.stop();
    }
    orb::hide_orb();
}

pub(in crate::overlay::computer_control) fn submit_typed(text: &str) {
    let text = text.trim();
    if text.chars().count() > DEFAULT_MAX_COMMAND_CHARS {
        notice::command_too_long(DEFAULT_MAX_COMMAND_CHARS);
    } else if !text.is_empty()
        && let Some(session) = lock_unpoisoned(&SESSION).as_ref()
        && session.handle.is_running()
    {
        let goal_id = stage::begin_command();
        session.handle.submit_goal(goal_id, text.to_string());
    }
}

pub(in crate::overlay::computer_control) fn tell(what: &str) {
    if let Some(session) = lock_unpoisoned(&SESSION).as_ref() {
        session.handle.send_event(what.to_string());
    }
}

pub(in crate::overlay::computer_control) fn stop_acting() {
    if let Some(session) = lock_unpoisoned(&SESSION).as_ref() {
        session.handle.user_takeover(Stopped::PressedStop);
    }
}

pub(in crate::overlay::computer_control) fn toggle_voice() {
    if let Some(session) = lock_unpoisoned(&SESSION).as_ref()
        && let Some((voice_on, ear_on)) = session.orb_audio.toggle_voice()
    {
        session.handle.set_switches(voice_on, ear_on);
        stage::switches(voice_on, ear_on);
    }
}

pub(in crate::overlay::computer_control) fn toggle_ear() {
    if let Some(session) = lock_unpoisoned(&SESSION).as_ref()
        && let Some((voice_on, ear_on)) = session.orb_audio.toggle_ear()
    {
        session.handle.set_switches(voice_on, ear_on);
        stage::switches(voice_on, ear_on);
    }
}

pub(in crate::overlay::computer_control) fn shown_screen() -> Option<Screen> {
    lock_unpoisoned(&SESSION)
        .as_ref()
        .and_then(|s| s.handle.shown_screen())
}

pub(in crate::overlay::computer_control) fn shown_control(id: usize) -> Option<ControlSummary> {
    lock_unpoisoned(&SESSION)
        .as_ref()
        .and_then(|s| s.handle.shown_control(id))
}

// ---- orb states matching `STATES` in orb.html ----

pub(in crate::overlay::computer_control) fn resting(microphone: bool) {
    let icon = if microphone { "graphic_eq" } else { "keyboard" };
    if set_state("idle", Some(icon)) {
        orb::restore_home();
    }
}

pub(in crate::overlay::computer_control) fn thinking() {
    set_state("thinking", None);
}

pub(in crate::overlay::computer_control) fn responding() {
    set_state("responding", None);
}

pub(in crate::overlay::computer_control) fn set_error() {
    set_state("error", None);
}

pub(in crate::overlay::computer_control) fn show_action(action: &Action) {
    let (state, icon) = match action {
        Action::Click { .. } | Action::Switch { .. } => ("click", None),
        Action::Type { .. } | Action::Press { .. } | Action::HoldKey { .. } => ("type", None),
        Action::Scroll { direction, .. } | Action::KeepScrolling { direction, .. } => {
            let icon = match direction {
                Direction::Up => "keyboard_double_arrow_up",
                Direction::Down => "keyboard_double_arrow_down",
                Direction::Left => "keyboard_double_arrow_left",
                Direction::Right => "keyboard_double_arrow_right",
            };
            ("scroll", Some(icon))
        }
        Action::ScrollTo { .. } => ("scroll", None),
        Action::Drag { .. }
        | Action::MovePath { .. }
        | Action::MoveRelative { .. }
        | Action::MouseDown { .. }
        | Action::MouseUp { .. } => ("drag", None),
        Action::Open { .. } => ("launch", None),
        Action::SwitchTo { .. } | Action::SelectTab { .. } | Action::CloseTab { .. } => {
            ("navigate", None)
        }
        Action::WaitFor { .. } => ("wait", None),
        Action::PointAt | Action::Hover | Action::ReadText { .. } => ("point", None),
    };
    set_state(state, icon);
}

fn set_state(state: &'static str, icon: Option<&'static str>) -> bool {
    let mut last = lock_unpoisoned(&LAST);
    if *last == (state, icon) {
        return false;
    }
    *last = (state, icon);
    trace::record(format_args!(
        "event=orb_state state={state} icon={}",
        icon.unwrap_or("default")
    ));
    orb::post_orb_script(state_script(*last));
    true
}

pub(in crate::overlay::computer_control) fn current_state_script() -> String {
    state_script(*lock_unpoisoned(&LAST))
}

fn state_script((state, icon): OrbState) -> String {
    let command = match icon {
        Some(name) => format!("window.cc.setIcon('{name}');"),
        None => String::new(),
    };
    format!("if(window.cc){{window.cc.setState('{state}');{command}}}")
}

pub(in crate::overlay::computer_control) fn sound_level(level: f32) {
    static LAST_LEVEL: Mutex<Option<(Instant, f32)>> = Mutex::new(None);
    let mut last = lock_unpoisoned(&LAST_LEVEL);
    let level = level.clamp(0.0, 1.0);
    let news = last
        .is_none_or(|(at, shown)| at.elapsed() >= LEVEL_EVERY && (level > 0.01 || shown > 0.01));
    if news {
        *last = Some((Instant::now(), level));
        orb::post_orb_script(format!("window.cc&&window.cc.setAudio({level:.3});"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_shown_exists_on_the_page() {
        let page = include_str!("../orb/orb.html");
        for state in [
            "idle",
            "thinking",
            "responding",
            "error",
            "click",
            "type",
            "scroll",
            "drag",
            "launch",
            "navigate",
            "wait",
            "point",
        ] {
            assert!(page.contains(&format!("label:'{state}'")), "{state}");
        }
    }

    #[test]
    fn a_session_that_ends_in_any_way_stops_what_works_for_it() {
        for (session, ends_well) in [
            (Box::new(|| Ok(())) as Box<dyn FnOnce() -> Result<()>>, true),
            (Box::new(|| Err(anyhow!("no connection"))), false),
            (Box::new(|| panic!("a defect")), false),
        ] {
            let stop = AtomicBool::new(false);
            assert_eq!(run_to_the_end(&stop, session).is_ok(), ends_well);
            assert!(stop.load(Ordering::SeqCst));
        }
    }

    #[test]
    fn an_ending_session_does_not_take_the_next_ones_orb() {
        let ended = Arc::new(AtomicBool::new(true));
        *lock_unpoisoned(&STOP) = Arc::new(AtomicBool::new(false));
        ACTIVE.store(true, Ordering::SeqCst);
        release(&ended, false);
        assert!(is_active());
        ACTIVE.store(false, Ordering::SeqCst);
    }
}
