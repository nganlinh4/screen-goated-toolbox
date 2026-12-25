//! Keeps at most one server running: started beside the work, replaced when it
//! hangs, unloaded when nobody asks it anything.
//!
//! ```text
//!  session starts ─► start (may download) ─┐
//!  a question finds no server ─► start ────┴─► ready ─► idle ─► unloaded
//!                                               └─► hangs ─► stopped, a pause
//! ```

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use anyhow::Result;

use super::hardware;
use super::setup::{Download, Setup};
use super::worker::Worker;
use crate::component_registry::visual_grounder::{self, VisualGrounderUse};
use crate::win_raii::lock_unpoisoned;

/// Starting reads and checks the whole model, so a failed start is not
/// repeated with every click.
const PAUSE_AFTER_FAILURE: Duration = Duration::from_secs(60);
const LOOK_FOR_IDLE_EVERY: Duration = Duration::from_secs(5);
const UNLOAD_AFTER: Duration = Duration::from_secs(300);
/// Longer than any one question takes. Someone who opens the orb again at once
/// finds the server still there.
const UNLOAD_AFTER_SESSION: Duration = Duration::from_secs(20);

/// What is running, being started, or resting after a failure.
struct Slot<W> {
    worker: Option<Arc<W>>,
    /// Set to call off the start that is going on.
    start: Option<Arc<AtomicBool>>,
    failed: Option<Instant>,
    in_session: bool,
}

static SLOT: Mutex<Slot<Worker>> = Mutex::new(Slot::new());

fn slot() -> MutexGuard<'static, Slot<Worker>> {
    lock_unpoisoned(&SLOT)
}

impl<W> Slot<W> {
    const fn new() -> Self {
        Self {
            worker: None,
            start: None,
            failed: None,
            in_session: false,
        }
    }

    /// Claim the only start there may be at a time.
    fn claim(&mut self) -> Option<Arc<AtomicBool>> {
        let rests = self
            .failed
            .is_some_and(|at| at.elapsed() < PAUSE_AFTER_FAILURE);
        if self.worker.is_some() || self.start.is_some() || rests {
            return None;
        }
        Some(Arc::clone(self.start.insert(Arc::default())))
    }

    /// Take in what the start with this signal came to. A start that was called
    /// off gets its worker back, to end it.
    fn settle(&mut self, cancelled: &Arc<AtomicBool>, started: Option<W>) -> Settled<W> {
        let is_wanted = self
            .start
            .take_if(|start| Arc::ptr_eq(start, cancelled))
            .is_some();
        match started {
            Some(worker) if is_wanted => {
                let worker = Arc::new(worker);
                self.failed = None;
                self.worker = Some(Arc::clone(&worker));
                Settled::Kept(Arc::downgrade(&worker))
            }
            Some(worker) => Settled::Unwanted(worker),
            None => {
                if is_wanted {
                    self.failed = Some(Instant::now());
                }
                Settled::Nothing
            }
        }
    }

    fn call_off(&mut self) {
        if let Some(start) = self.start.take() {
            start.store(true, Ordering::Release);
        }
    }

    /// Take `worker` out of use. False when that has happened before.
    fn give_up(&mut self, worker: &Arc<W>) -> bool {
        let given_up = self
            .worker
            .take_if(|current| Arc::ptr_eq(current, worker))
            .is_some();
        if given_up {
            self.failed = Some(Instant::now());
        }
        given_up
    }
}

enum Settled<W> {
    Kept(Weak<W>),
    Unwanted(W),
    Nothing,
}

/// A start that ends without a result, by a panic too, frees its claim.
struct Claim(Arc<AtomicBool>);

impl Drop for Claim {
    fn drop(&mut self) {
        slot().settle(&self.0, None);
    }
}

/// The server, when it can answer now.
pub(super) fn ready() -> Option<Arc<Worker>> {
    let worker = slot().worker.clone()?;
    if worker.is_alive() {
        return Some(worker);
    }
    give_up(&worker);
    None
}

/// The same, and one gets started for the next question when there is none.
/// The question at hand never waits for that, nor for a download.
pub(super) fn ready_or_soon() -> Option<Arc<Worker>> {
    let worker = ready();
    if worker.is_none() {
        start(acquire_installed);
    }
    worker
}

/// Stop a server that no longer answers. The next one starts after a pause.
pub(super) fn give_up(worker: &Arc<Worker>) {
    let given_up = slot().give_up(worker);
    if given_up {
        worker.shutdown();
    }
}

/// A session began: have the server ready before its first question.
pub(super) fn session_began() {
    {
        let mut slot = slot();
        slot.in_session = true;
        slot.failed = None;
    }
    start(install);
}

/// The session is over: nothing more is fetched or started for it.
pub(super) fn session_ended() {
    let mut slot = slot();
    slot.in_session = false;
    slot.call_off();
}

/// Stop at once, and let go of the installed files.
pub(super) fn stop() {
    let worker = {
        let mut slot = slot();
        slot.call_off();
        slot.worker.take()
    };
    if let Some(worker) = worker {
        worker.shutdown();
    }
}

fn start(acquire: fn(&Arc<AtomicBool>) -> Result<VisualGrounderUse>) {
    // Before anything is fetched that could never run here.
    if !hardware::has_enough_memory() || !visual_grounder::delivery_available() {
        return;
    }
    let Some(claim) = slot().claim().map(Claim) else {
        return;
    };
    std::thread::spawn(move || {
        let started = acquire(&claim.0).and_then(|files| Worker::start(files, &claim.0));
        if let Err(error) = &started {
            crate::log_info!("[Control] no local visual grounder: {error:#}");
        }
        let settled = slot().settle(&claim.0, started.ok());
        match settled {
            Settled::Kept(worker) => unload_when_idle(&worker),
            Settled::Unwanted(worker) => worker.shutdown(),
            Settled::Nothing => {}
        }
    });
}

fn acquire_installed(_: &Arc<AtomicBool>) -> Result<VisualGrounderUse> {
    visual_grounder::acquire_installed()
}

/// Fetches whatever part is still missing, the VC runtime of an older install
/// too.
fn install(cancelled: &Arc<AtomicBool>) -> Result<VisualGrounderUse> {
    use crate::component_registry::install_notice::notify_install_failed;
    use crate::overlay::auto_copy_badge::{
        DownloadProgressBadge, NotificationType, format_locale, locale_text,
        show_detailed_notification,
    };

    if let Ok(installed) = visual_grounder::acquire_installed() {
        return Ok(installed);
    }
    let badge = DownloadProgressBadge::new(&visual_grounder::download_title());
    let download = Download::default();
    let installed = visual_grounder::ensure(cancelled, |done, total| {
        download.received();
        badge.report(done, total);
    });
    badge.finish();
    let name = visual_grounder::localized_name();
    match &installed {
        // The progress alone would vanish without a word about how it ended.
        Ok(_) if download.ended(Some(Setup::Installed)) => {
            let title = format_locale(
                locale_text().component_installed_fmt,
                &[("name", name.as_str())],
            );
            show_detailed_notification(&title, "", NotificationType::Success);
        }
        Ok(_) => {}
        Err(error) => {
            let was_called_off = cancelled.load(Ordering::Acquire);
            download.ended((!was_called_off).then_some(Setup::Failed));
            notify_install_failed(&name, error, cancelled);
        }
    }
    installed
}

/// Free the memory once nobody has asked anything for a while.
fn unload_when_idle(worker: &Weak<Worker>) {
    loop {
        std::thread::sleep(LOOK_FOR_IDLE_EVERY);
        let idle = {
            let mut slot = slot();
            let after = match slot.in_session {
                true => UNLOAD_AFTER,
                false => UNLOAD_AFTER_SESSION,
            };
            let is_current = |current: &Arc<Worker>| Weak::ptr_eq(&Arc::downgrade(current), worker);
            if !slot.worker.as_ref().is_some_and(is_current) {
                return;
            }
            slot.worker.take_if(|worker| worker.idle_for() >= after)
        };
        if let Some(worker) = idle {
            crate::log_info!("[Control] unloading the idle local visual grounder");
            worker.shutdown();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_start_runs_at_a_time_and_its_worker_is_kept() {
        let mut slot = Slot::<&str>::new();
        let start = slot.claim().unwrap();
        assert!(slot.claim().is_none());
        assert!(matches!(slot.settle(&start, Some("one")), Settled::Kept(_)));
        assert!(slot.claim().is_none());
        assert_eq!(slot.worker.as_deref(), Some(&"one"));
    }

    #[test]
    fn a_start_that_was_called_off_leaves_nothing_behind() {
        let mut slot = Slot::<&str>::new();
        let old = slot.claim().unwrap();
        slot.call_off();
        assert!(old.load(Ordering::Acquire));
        // The next session does not have to wait for the old start to end.
        let new = slot.claim().unwrap();
        assert!(matches!(
            slot.settle(&old, Some("late")),
            Settled::Unwanted("late")
        ));
        assert!(matches!(slot.settle(&old, None), Settled::Nothing));
        assert!(slot.worker.is_none() && slot.failed.is_none());
        assert!(matches!(slot.settle(&new, Some("new")), Settled::Kept(_)));
    }

    #[test]
    fn a_failed_start_and_a_hung_worker_are_followed_by_a_pause() {
        let mut slot = Slot::<&str>::new();
        let start = slot.claim().unwrap();
        slot.settle(&start, None);
        assert!(slot.claim().is_none());

        slot.failed = None;
        let start = slot.claim().unwrap();
        slot.settle(&start, Some("hangs"));
        let hung = slot.worker.clone().unwrap();
        assert!(slot.give_up(&hung));
        assert!(!slot.give_up(&hung));
        assert!(slot.claim().is_none());
        slot.failed = Instant::now().checked_sub(PAUSE_AFTER_FAILURE);
        assert!(slot.claim().is_some());
    }
}
