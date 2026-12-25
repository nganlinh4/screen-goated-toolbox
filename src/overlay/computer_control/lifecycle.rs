//! Starting and ending a session, and what the orb shows meanwhile.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};

use super::hands::input::Direction;
use super::steps::Action;
use super::{grounder, notice, orb, session, stage};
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

pub fn is_active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Start a session; does nothing while one is running.
pub fn show_overlay() {
    let mut current = lock_unpoisoned(&STOP);
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return;
    }
    let key = match session::api_key() {
        Ok(key) => key,
        Err(error) => {
            ACTIVE.store(false, Ordering::SeqCst);
            notice::session_failed(&error);
            return;
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    *current = Arc::clone(&stop);
    drop(current);
    *lock_unpoisoned(&LAST) = ("", None);
    orb::show_orb();
    thinking();
    grounder::warm_up_async();
    std::thread::spawn(move || {
        let result = run_to_the_end(&stop, || session::run(&key, &stop));
        wait_for_the_hands();
        // Before the next session can warm it up.
        grounder::session_ended();
        let failed = result.is_err();
        if let Err(error) = result {
            crate::log_info!("[Control] session ended: {error:#}");
            // One that broke off did not come to this.
            stage::clear();
            stage::job(None);
            stage::hush(0);
            notice::session_failed(&error);
            set_state("error", None);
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

/// A session is over once no key or mouse button is held down for it.
fn wait_for_the_hands() {
    let started = Instant::now();
    while orb::hands_at_work() && started.elapsed() < LET_GO_WITHIN {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Free the session that owns `stop`. A failed one is freed before its red
/// orb leaves, so that a new one can start at once and keeps the orb.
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
    orb::hide_orb();
}

// ---- what the orb shows; the names are the `STATES` in orb.html ----

pub(super) fn resting(microphone: bool) {
    let icon = if microphone { "graphic_eq" } else { "keyboard" };
    if set_state("idle", Some(icon)) {
        orb::restore_home();
    }
}

pub(super) fn thinking() {
    set_state("thinking", None);
}

pub(super) fn responding() {
    set_state("responding", None);
}

pub(super) fn show_action(action: &Action) {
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
    super::trace::event!(
        "event=orb_state state={state} icon={}",
        icon.unwrap_or("default")
    );
    orb::post_orb_script(state_script(*last));
    true
}

/// Cold starts can receive activity before the WebView is ready.
pub(super) fn current_state_script() -> String {
    state_script(*lock_unpoisoned(&LAST))
}

fn state_script((state, icon): OrbState) -> String {
    let command = match icon {
        Some(name) => format!("window.cc.setIcon('{name}');"),
        None => String::new(),
    };
    format!("if(window.cc){{window.cc.setState('{state}');{command}}}")
}

/// How loud the user or the assistant is right now; the orb moves with it.
pub(super) fn sound_level(level: f32) {
    static LAST: Mutex<Option<(Instant, f32)>> = Mutex::new(None);
    let mut last = lock_unpoisoned(&LAST);
    let level = level.clamp(0.0, 1.0);
    let news = last.is_none_or(|(at, shown)| {
        // Silence is said once, not twelve times a second.
        at.elapsed() >= LEVEL_EVERY && (level > 0.01 || shown > 0.01)
    });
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
        let page = include_str!("orb/orb.html");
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
