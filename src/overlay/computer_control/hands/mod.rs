//! Runs requested steps in order on one thread, and reports each request.
//!
//! ```text
//!  session ──► submit ──► queue ──► step: find ─► check ─► show ─► act ─► rest
//!     ▲                                │ problem, stop, or a needed yes
//!     │                                ▼
//!     └── report + fresh picture ◄── end of request (later ones are skipped)
//! ```

mod browser;
mod diagnostics;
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
mod titles;
mod window_ctl;
mod work;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::eyes::{ControlSummary, Passage, Screen, View, Window};
use super::judge::Judge;
use super::steps::Plan;
use super::steps::batch::Batch;
use super::trace;
use reins::{Reins, Stopped, escape};

pub(super) use work::batch_progress;

/// Why a step did not finish.
#[derive(Debug)]
pub(super) enum Trouble {
    Stopped(Stopped),
    /// Stable diagnostic code and a private explanation for the model.
    Problem(&'static str, String),
}

impl Trouble {
    /// Nothing was done, because what it was meant for is not there.
    fn is_absence(&self) -> bool {
        matches!(
            self,
            Self::Problem("target_missing" | "target_timeout" | "words_not_found", _)
        )
    }
}

impl From<Stopped> for Trouble {
    fn from(why: Stopped) -> Self {
        Self::Stopped(why)
    }
}

impl From<anyhow::Error> for Trouble {
    fn from(error: anyhow::Error) -> Self {
        Self::Problem("operation_error", format!("{error:#}"))
    }
}

pub(super) enum Work {
    Steps(Plan),
    /// The same steps for many things.
    Batch(Batch),
    Look(look::Request),
    Read(Passage),
    Playback(playback::Request),
    /// Code of the brain, with all that Windows offers.
    Program(program::Request),
    /// Calls of the app's own functions that the judge was sure of.
    Native(Vec<native::Call>),
    OpenUrl(String),
    System(system::Request),
}

pub(super) struct Job {
    /// The provider's id for this call and the tool's name, echoed back.
    pub call: String,
    pub tool: String,
    pub work: Work,
}

pub(super) struct Report {
    pub call: String,
    pub tool: String,
    pub answer: Value,
    pub view: Option<View>,
    pub pictures: Vec<Picture>,
}

/// A picture beside the one of the screen, and what it shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Picture {
    pub label: String,
    pub jpeg: Vec<u8>,
}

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
            front_hwnd: view.front.as_ref().map(Window::handle_raw),
            front_title: view.front.as_ref().map(|window| window.title.clone()),
            controls: view.snapshot.controls.clone(),
        }
    }
}

pub(super) type LastShown = Arc<Mutex<Option<Shown>>>;

enum Order {
    Call(Job),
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

    /// Queue a request. Requests are taken one after another, and all of them
    /// share the reins, so one stop ends everything asked for so far.
    pub(super) fn submit(&self, job: Job) {
        if self.open_jobs.fetch_add(1, Ordering::SeqCst) == 0 {
            self.reins.next_request();
        }
        if self
            .queue
            .send((trace::batch(&job.tool), Order::Call(job)))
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

/// What the model is told about a request that ended.
pub(super) fn answer(
    finished: usize,
    asked: usize,
    notes: &[String],
    trouble: Option<&Trouble>,
) -> Value {
    let mut answer = json!({ "finished_steps": finished, "of": asked });
    if !notes.is_empty() {
        answer["notes"] = json!(notes);
    }
    match trouble {
        None => answer["status"] = "done".into(),
        Some(Trouble::Problem(_, what)) => {
            answer["status"] = "problem".into();
            answer["problem"] = what.as_str().into();
        }
        Some(Trouble::Stopped(why)) => {
            answer["status"] = "stopped".into();
            answer["because"] = why.reason().into();
            answer["next"] = "Do not continue on your own. Follow what the user says next. If \
                they only added something, finish the rest too."
                .into();
        }
    }
    answer
}

/// Notes about steps that may well have missed what they were meant for.
const CHANGED_NOTHING: &str = "changed nothing on the screen";
const PLACE_WAS_USED: &str = "so the place you gave was used";

/// Whether every step ran, but perhaps not as it was meant.
pub(super) fn is_doubtful(answer: &Value) -> bool {
    let notes = answer["notes"].as_array().into_iter().flatten();
    notes.filter_map(Value::as_str).any(|note| {
        [CHANGED_NOTHING, PLACE_WAS_USED]
            .iter()
            .any(|doubt| note.contains(doubt))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_that_may_have_missed_is_doubtful() {
        let answer = |note: &str| json!({ "status": "done", "notes": [note] });
        assert!(is_doubtful(&answer(&format!(
            "the click {CHANGED_NOTHING}"
        ))));
        assert!(!is_doubtful(&answer("\"Wrap\" is on now")));
        assert!(!is_doubtful(&json!({ "status": "done" })));
    }

    #[test]
    fn each_ending_tells_the_model_what_to_do_next() {
        let done = answer(2, 2, &[], None);
        assert_eq!(done["status"], "done");
        assert!(done.get("notes").is_none());

        let problem = Trouble::Problem("target_missing", "not found".to_string());
        let problem = answer(1, 2, &["typed".to_string()], Some(&problem));
        assert_eq!(
            (&problem["status"], &problem["problem"]),
            (&json!("problem"), &json!("not found"))
        );

        let stopped = Trouble::Stopped(Stopped::UserSpoke);
        let stopped = answer(0, 3, &[], Some(&stopped));
        assert_eq!(stopped["because"], "the user started speaking");
    }

    #[test]
    fn a_stop_with_nothing_running_does_not_touch_the_next_request() {
        let hands = Hands::new(Judge::new(String::new()), LastShown::default());
        hands.stop(Stopped::UserSpoke);
        assert_eq!(hands.reins().check(), Ok(()));
    }
}
