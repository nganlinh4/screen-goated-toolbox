//! Carrying out one step: find it, check it, show it, do it.

mod aim;
mod batch;
mod click;
mod focus;
mod keep;
pub(super) mod motion;
mod parting;
mod reading;
mod reveal;
mod start;
mod surprise;
mod tools;
mod tooltip;
mod wait;
mod write;

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use anyhow::Result;
use serde_json::json;

use super::input::{self, HeldButton};
use super::program::Bench;
use super::reins::Reins;
use super::{
    CHANGED_NOTHING, Job, LastShown, Order, PLACE_WAS_USED, Picture, Report, Trouble, answer,
};
use crate::overlay::computer_control::eyes::{
    Eyes, One, Patience, Screen, View, Window, front, wait_for_rest,
};
use crate::overlay::computer_control::judge::Judge;
use crate::overlay::computer_control::steps::{Action, Plan, Step};
use crate::overlay::computer_control::{lifecycle, orb, stage, trace};
use crate::win_raii::lock_unpoisoned;
use aim::renamed;
pub(in crate::overlay::computer_control) use batch::progress as batch_progress;
use motion::{AtWork, within_reach};
use parting::AtStart;

/// How often to look for something that is on its way.
const LOOK_AGAIN: Duration = Duration::from_millis(90);
const MENU_COMES_WITHIN: Duration = Duration::from_millis(1000);
const BETWEEN_NOTCHES: Duration = Duration::from_millis(22);
const SMOOTH_SCROLL_TICK: Duration = Duration::from_millis(25);
const SMOOTH_CHECK_EVERY: Duration = Duration::from_millis(400);
const END_OF_PAGE: Duration = Duration::from_millis(1600);
const HOVER_SETTLE: Duration = Duration::from_millis(220);
const LONGEST_READING: Duration = Duration::from_secs(600);
/// Time for the focus to move on after a tab.
const KEYS_LAND: Duration = Duration::from_millis(40);
/// How long a ring marks what is being touched, and what is being pointed at.
const MARK_SECONDS: f64 = 1.1;
const POINT_SECONDS: f64 = 6.0;

pub(super) struct Worker {
    reports: Sender<Report>,
    reins: Arc<Reins>,
    judge: Judge,
    shown: LastShown,
}

/// What came of all steps of a request.
struct Outcome {
    body: serde_json::Value,
    pointer_mark: Option<(i32, i32)>,
    motion_frames: Vec<Picture>,
}

impl Outcome {
    /// None of the `asked` steps could begin.
    fn failed(asked: usize, trouble: &Trouble) -> Self {
        trace::event!("event=batch_failed reason=screen_setup");
        Self {
            body: answer(0, asked, &[], Some(trouble)),
            pointer_mark: None,
            motion_frames: Vec::new(),
        }
    }
}

/// State of one request.
struct Run<'a> {
    worker: &'a Worker,
    eyes: &'a Eyes,
    screen: Screen,
    /// Something was opened, so places from the old picture are void.
    moved_on: bool,
    /// An earlier step in this batch already ran, so new controls may still be appearing.
    after_prior_step: bool,
    /// This step types on in the field where the one before left off.
    types_on: bool,
    /// The next step only types on where this one leaves off.
    keys_go_on: bool,
    /// This step is left out when its target is not there.
    is_optional: bool,
    /// The control that this pass of a batch is about.
    it: Option<One>,
    /// The text in front before the first step, if a later one reads it.
    text_before: Option<u64>,
    /// The app the keys are meant for, and its window once that is known.
    app: Option<&'a str>,
    right_window: Option<Window>,
    /// Last owner window matched by title in this batch for `select_tab`/`close_tab`.
    last_tab_window: Option<(String, Window)>,
    /// The window in front when the latest step began.
    in_front: Option<Window>,
    at_start: AtStart,
    /// Pixel coordinate where the last pointer action landed for visual crosshair calibration.
    last_pointer: Cell<Option<(i32, i32)>>,
    /// Mouse buttons held across steps of this batch. Dropping them lets go.
    held_buttons: Vec<HeldButton<'a>>,
    /// Chronological motion frames captured during `wait_for`.
    motion_frames: Vec<Picture>,
}

impl Worker {
    pub(super) fn new(
        reports: Sender<Report>,
        reins: Arc<Reins>,
        judge: Judge,
        shown: LastShown,
    ) -> Self {
        Self {
            reports,
            reins,
            judge,
            shown,
        }
    }

    pub(super) fn run(
        mut self,
        orders: &Receiver<(Option<trace::Context>, Order)>,
        mut count: Arc<AtomicUsize>,
    ) {
        let mut eyes = Eyes::new();
        let mut bench = Bench::default();
        let mut failed = false;
        while let Ok((context, order)) = orders.recv() {
            let open_jobs = count.as_ref();
            trace::enter(context);
            if eyes.is_err() {
                eyes = Eyes::new();
            }
            let job = match order {
                Order::Next(reins, reports, jobs) => {
                    self.reins = reins;
                    self.reports = reports;
                    count = jobs;
                    failed = false;
                    continue;
                }
                previous if failed || self.reins.is_stopped() => {
                    trace::event!("event=skipped reason=previous_problem");
                    if let Order::Call(job) = previous {
                        let skipped =
                            json!({"status":"skipped","because":"an earlier step had a problem"});
                        self.report(job, skipped, None, Vec::new(), open_jobs);
                    }
                    failed = open_jobs.load(Ordering::SeqCst) != 0;
                    continue;
                }
                Order::Call(job) => job,
            };
            trace::event!("event=batch_start");
            let clean = self.serve(eyes.as_ref(), &mut bench, job, open_jobs);
            failed = !clean && open_jobs.load(Ordering::SeqCst) != 0;
        }
    }

    fn report(
        &self,
        job: Job,
        answer: serde_json::Value,
        view: Option<View>,
        pictures: Vec<Picture>,
        open_jobs: &AtomicUsize,
    ) {
        trace::event!(
            "event=batch_end tool={} status={} finished={} planned={} doubtful={} picture={}",
            trace::tool_name(&job.tool),
            trace::status(&answer),
            answer["finished_steps"].as_u64().unwrap_or(0),
            answer["of"].as_u64().unwrap_or(0),
            super::is_doubtful(&answer),
            view.is_some()
        );
        // Before the session hears of it, as it watches the mouse from then on.
        self.reins.end_request();
        let _ = self.reports.send(Report {
            call: job.call,
            tool: job.tool,
            answer,
            view,
            pictures,
        });
        open_jobs.fetch_sub(1, Ordering::SeqCst);
    }

    fn carry_out(&self, eyes: &Eyes, plan: &Plan) -> Outcome {
        let count = plan.steps.len();
        let mut run = match self.start_run(eyes) {
            Ok(run) => run,
            Err(error) => return Outcome::failed(count, &Trouble::from(error)),
        };
        run.app = plan.app.as_deref();
        let _at_work = AtWork::begin();
        let mut notes = Vec::new();
        let (finished, trouble) = match run.all(&plan.steps, &mut notes) {
            Err((finished, trouble)) => (finished, Some(trouble)),
            Ok(()) => {
                run.held_buttons.clear();
                // At rest before the picture; a stop now is about what comes next.
                let _ = wait_for_rest(run.screen, Patience::PICTURE, &self.reins);
                let trouble = run.no_surprise(None).err();
                if let Some(Trouble::Problem(reason, _)) = &trouble {
                    trace::event!("event=after_steps reason={reason}");
                }
                (count, trouble)
            }
        };
        run.held_buttons.clear();
        Outcome {
            body: answer(finished, count, &notes, trouble.as_ref()),
            pointer_mark: run.last_pointer.get(),
            motion_frames: std::mem::take(&mut run.motion_frames),
        }
    }

    fn start_run<'a>(&'a self, eyes: &'a Eyes) -> Result<Run<'a>> {
        let screen = match lock_unpoisoned(&self.shown).as_ref() {
            Some(shown) => shown.screen,
            None => Screen::in_use()?,
        };
        Ok(Run {
            worker: self,
            eyes,
            screen,
            moved_on: false,
            after_prior_step: false,
            types_on: false,
            keys_go_on: false,
            is_optional: false,
            it: None,
            text_before: None,
            app: None,
            right_window: None,
            last_tab_window: None,
            in_front: front(),
            at_start: AtStart::now(),
            last_pointer: Cell::new(None),
            held_buttons: Vec::new(),
            motion_frames: Vec::new(),
        })
    }
}

fn window_title() -> String {
    front().map(|window| window.title).unwrap_or_default()
}

/// All notes about one step as one.
fn joined<const N: usize>(notes: [Option<String>; N]) -> Option<String> {
    let notes: Vec<String> = notes.into_iter().flatten().collect();
    (!notes.is_empty()).then(|| notes.join("; "))
}

impl Run<'_> {
    fn reins(&self) -> &Reins {
        &self.worker.reins
    }

    /// Every step in order. A problem comes with the number of steps before it.
    fn all(&mut self, steps: &[Step], notes: &mut Vec<String>) -> Result<(), (usize, Trouble)> {
        self.remember_text(steps);
        for (index, step) in steps.iter().enumerate() {
            let next = steps.get(index + 1);
            self.after_prior_step |= index > 0;
            self.types_on = index > 0 && steps[index - 1].types_on_in(step);
            self.keys_go_on = next.is_some_and(|next| step.keys_go_on_in(next));
            self.is_optional = step.is_optional;
            let done = super::diagnostics::step(index + 1, step, || {
                self.is_right_app(step)?;
                let note = self.step(step)?;
                self.no_surprise(next)?;
                Ok(note)
            });
            let note = match done {
                Err(trouble) if step.is_optional && trouble.is_absence() => {
                    Some(format!("left out, {} is not there", step.target.label()))
                }
                Err(trouble) => return Err((index, trouble)),
                Ok(note) => note,
            };
            notes.extend(note.map(|note| format!("step {}: {note}", index + 1)));
        }
        Ok(())
    }

    fn step(&mut self, step: &Step) -> Result<Option<String>, Trouble> {
        self.reins().check()?;
        if step.action.uses_input() {
            within_reach()?;
        }
        lifecycle::show_action(&step.action);
        match &step.action {
            Action::Click { button, times } => self.click(step, *button, *times),
            Action::Hover => {
                let spot = self.locate(&step.target)?;
                let place = spot.place();
                input::glide_to(place, self.reins())?;
                self.last_pointer.set(Some(place));
                self.reins().pause(HOVER_SETTLE)?;
                Ok(renamed(&step.target, &spot))
            }
            Action::Switch { on } => self.switch(step, *on),
            Action::Type { text, replace } => self.type_into(step, text, *replace),
            Action::Press { chords, keys } => {
                if step.target.id.is_some() || step.target.name.is_some() {
                    let spot = self.locate(&step.target)?;
                    self.go_to(&spot)?;
                    input::click(input::Button::Left, 1, self.reins())?;
                }
                self.keys_keep_other_windows(chords)?;
                let before = (!self.keys_go_on && keep::shows_itself(chords))
                    .then(|| self.screen.fine_look())
                    .transpose()?;
                input::press_chords(chords, self.reins())?;
                self.rest_after_keys()?;
                Ok(match before {
                    Some(before) if !self.shows_more_than(&before)? => {
                        Some(format!("{keys} {CHANGED_NOTHING}"))
                    }
                    _ => None,
                })
            }
            Action::HoldKey {
                chord, duration_ms, ..
            } => self.hold_key(step, chord, *duration_ms),
            Action::Scroll { direction, notches } => {
                let elsewhere = self.aim_wheel(&step.target)?;
                Ok(joined([elsewhere, self.scroll(*direction, *notches)?]))
            }
            Action::ScrollTo { words } => self.scroll_to(words),
            Action::KeepScrolling { direction, speed } => {
                let elsewhere = self.aim_wheel(&step.target)?;
                Ok(joined([
                    elsewhere,
                    self.keep_scrolling(*direction, *speed)?,
                ]))
            }
            Action::Drag { to } => {
                let from = self.locate(&step.target)?;
                let to = self.locate(to)?;
                self.go_to(&from)?;
                stage::mark(to.area, MARK_SECONDS);
                let end = to.area.center();
                input::drag_to(end, self.reins())?;
                self.last_pointer.set(Some(end));
                self.rest(Patience::STEP)?;
                Ok(None)
            }
            Action::MovePath {
                points,
                hold_button,
                duration_ms,
            } => self.move_path(points, *hold_button, *duration_ms),
            Action::MoveRelative {
                dx,
                dy,
                hold_button,
                duration_ms,
            } => self.move_relative(*dx, *dy, *hold_button, *duration_ms),
            Action::MouseDown { button } => self.mouse_down(&step.target, *button),
            Action::MouseUp { button } => self.mouse_up(&step.target, *button),
            Action::Open { what, also } => self.open(what, also.as_deref()),
            Action::SwitchTo { window } => self.switch_to(Some(window), None),
            Action::SelectTab { window, tab } => self.switch_to(window.as_deref(), Some(tab)),
            Action::CloseTab { window, tab } => self.close_tab(window.as_deref(), tab.as_deref()),
            Action::WaitFor { seconds } => self.wait_for(&step.target, *seconds),
            Action::ReadText { words } => self.read_text(&step.target, words.as_deref()),
            Action::PointAt => {
                let spot = self.locate(&step.target)?;
                stage::mark(spot.area, POINT_SECONDS);
                Ok(renamed(&step.target, &spot))
            }
        }
    }

    fn scroll(&self, direction: input::Direction, notches: u32) -> Result<Option<String>, Trouble> {
        let before = self.screen.fine_look()?;
        for _ in 0..notches {
            input::wheel(direction)?;
            self.reins().pause(BETWEEN_NOTCHES)?;
        }
        self.rest(Patience::STEP)?;
        let has_moved = self.shows_more_than(&before)?;
        Ok((!has_moved).then(|| {
            format!("scrolling {CHANGED_NOTHING}; it may be at its end, or the wrong part of it")
        }))
    }

    fn rest(&self, patience: Patience) -> Result<(), Trouble> {
        Ok(wait_for_rest(self.screen, patience, self.reins())?)
    }

    /// Nobody waits for the screen between two words of the same typing.
    fn rest_after_keys(&self) -> Result<(), Trouble> {
        if self.keys_go_on {
            return Ok(self.reins().pause(KEYS_LAND)?);
        }
        self.rest(Patience::STEP)
    }

    pub(super) fn push_motion_frame(&mut self, jpeg: Vec<u8>) {
        let number = self.motion_frames.len() + 1;
        if number <= 3 {
            let label = format!("Motion frame {number} captured during the previous wait_for");
            self.motion_frames.push(Picture { label, jpeg });
        }
    }

    /// Another window is in front: follow it to its monitor.
    fn arrive(&mut self, patience: Patience) -> Result<(), Trouble> {
        self.screen = Screen::in_use()?;
        self.moved_on = true;
        self.rest(patience)
    }
}
