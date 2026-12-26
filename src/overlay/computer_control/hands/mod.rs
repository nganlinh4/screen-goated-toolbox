//! Runs requested steps in order on one thread, and reports each request.

mod browser;
#[cfg(test)]
pub(super) mod fence;
pub(super) mod files;
pub(super) mod input;
pub(super) mod keys;
pub(super) mod look;
pub(super) mod native;
pub(super) mod open;
pub(super) mod playback;
pub(super) mod program;
pub(super) mod reins;
mod showing;
pub(super) mod system;
mod window_ctl;
mod work;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

pub(in crate::overlay::computer_control) use sgt_control_core::hands_shared::{
    CHANGED_NOTHING, PLACE_WAS_USED, answer, is_doubtful,
};
use sgt_control_core::judge::Judge;
use sgt_control_core::trace;
pub(in crate::overlay::computer_control) use sgt_control_core::types::{
    Job, Picture, Report, Stopped, Trouble,
};

use super::eyes::{ControlSummary, Screen, View};
use reins::{Reins, escape};
pub(super) use work::batch_progress;

/// What the model decided on: the picture it saw last. Its coordinates and
/// `#id`s mean nothing without it.
#[derive(Clone)]
pub(super) struct Shown {
    pub screen: Screen,
    pub glance: Vec<u8>,
    pub front_hwnd: Option<isize>,
    pub front_title: Option<String>,
    pub controls: Vec<ControlSummary>,
}

impl From<&View> for Shown {
    fn from(view: &View) -> Self {
        Self {
            screen: view.screen,
            glance: view.glance.clone(),
            front_hwnd: (view.front_id != 0).then_some(view.front_id as isize),
            front_title: (!view.front_title.is_empty()).then(|| view.front_title.clone()),
            controls: view.snapshot.controls.clone(),
        }
    }
}

pub(super) type LastShown = Arc<Mutex<Option<Shown>>>;

enum Order {
    Call(Box<Job>),
    /// Fence cancelled work in the same serial queue, including late reports.
    Next(Arc<Reins>, Sender<Report>, Arc<AtomicUsize>),
}

pub(super) struct Hands {
    queue: Sender<(Option<trace::Context>, Order)>,
    reports: Receiver<Report>,
    reins: Arc<Reins>,
    open_jobs: Arc<AtomicUsize>,
    _escape: escape::Watch,
}

impl Hands {
    pub(super) fn new(judge: Judge, shown: LastShown) -> Self {
        let (queue, jobs) = channel();
        let (sender, reports) = channel();
        let reins = Arc::new(Reins::default());
        let open_jobs = Arc::new(AtomicUsize::new(0));
        let worker = work::Worker::new(sender, Arc::clone(&reins), judge, shown);
        let count = Arc::clone(&open_jobs);
        std::thread::spawn(move || worker.run(&jobs, count));
        Self {
            queue,
            reports,
            reins,
            open_jobs,
            _escape: escape::Watch::start(),
        }
    }

    pub(super) fn submit(&self, job: Job) {
        if self.open_jobs.fetch_add(1, Ordering::SeqCst) == 0 {
            self.reins.next_request();
        }
        if self
            .queue
            .send((trace::batch(&job.tool), Order::Call(Box::new(job))))
            .is_err()
        {
            self.open_jobs.fetch_sub(1, Ordering::SeqCst);
        }
    }

    pub(super) fn is_busy(&self) -> bool {
        self.open_jobs.load(Ordering::SeqCst) > 0
    }

    pub(super) fn stop(&self, why: Stopped) {
        if self.is_busy() {
            self.reins.stop(why);
        }
    }

    pub(super) fn retire(&mut self, why: Stopped) {
        self.reins.stop(why);
        self.reins = Arc::default();
        self.open_jobs = Arc::default();
        let (sender, reports) = channel();
        self.reports = reports;
        let next = Order::Next(Arc::clone(&self.reins), sender, Arc::clone(&self.open_jobs));
        let _ = self.queue.send((None, next));
    }

    pub(super) fn reins(&self) -> &Reins {
        &self.reins
    }

    pub(super) fn next_report(&self) -> Option<Report> {
        self.reports.try_recv().ok()
    }
}

impl Drop for Hands {
    fn drop(&mut self) {
        self.reins.stop(Stopped::Withdrawn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::host::transport::WindowsHostTransport;

    #[test]
    fn a_stop_with_nothing_running_does_not_touch_the_next_request() {
        let judge = Judge::new(String::new(), Arc::new(WindowsHostTransport));
        let hands = Hands::new(judge, LastShown::default());
        hands.stop(Stopped::UserSpoke);
        assert_eq!(hands.reins().check(), Ok(()));
    }
}
