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
mod tools;
mod tooltip;
mod wait;
mod write;

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::json;
use sgt_control_core::hands_shared::{
    belongs_to_app, check_unexpected_dialog, goes_to_the_front, trace_step,
};
use sgt_control_core::judge::Judge;
use sgt_control_core::steps::{Action, Plan, Step};
use sgt_control_core::trace;
use sgt_control_core::types::{Outcome, RejectedTarget, ResolvedTargetInfo};

use super::input::{self, HeldButton};
use super::keys::chords_to_vks;
use super::program::Bench;
use super::reins::Reins;
use super::{
    CHANGED_NOTHING, Job, LastShown, Order, PLACE_WAS_USED, Picture, Report, Trouble, answer,
};
use crate::overlay::computer_control::eyes::{
    Eyes, One, Patience, Screen, Window, click_point, front, screen_fine_look, screen_in_use,
    wait_for_rest,
};
use crate::overlay::computer_control::{host, orb, stage};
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
const COMES_WITHIN: Duration = Duration::from_millis(1500);

pub(super) struct Worker {
    reports: Sender<Report>,
    reins: Arc<Reins>,
    judge: Judge,
    shown: LastShown,
}

/// What came of all steps of a request.
#[derive(Default)]
struct RunMeta {
    outcome: Outcome,
    resolved_targets: Vec<ResolvedTargetInfo>,
}

impl RunMeta {
    /// None of the `asked` steps could begin.
    fn failed(asked: usize, trouble: &Trouble) -> Self {
        sgt_control_core::trace_event!("event=batch_failed reason=screen_setup");
        Self {
            outcome: Outcome {
                body: answer(0, asked, &[], Some(trouble)),
                pointer_mark: None,
                motion_frames: Vec::new(),
            },
            resolved_targets: Vec::new(),
        }
    }
}

/// State of one request.
struct Run<'a> {
    worker: &'a Worker,
    eyes: &'a Eyes,
    screen: Screen,
    goal: String,
    rejected_targets: Vec<RejectedTarget>,
    pre_vet_answered: bool,
    changes_state: bool,
    resolved_doubted: bool,
    resolved_targets: RefCell<Vec<ResolvedTargetInfo>>,
    current_url: Option<String>,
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
                    sgt_control_core::trace_event!("event=skipped reason=previous_problem");
                    if let Order::Call(job) = previous {
                        let skipped =
                            json!({"status":"skipped","because":"an earlier step had a problem"});
                        let empty = tools::ReportMeta {
                            answer: skipped,
                            ..Default::default()
                        };
                        self.report(*job, empty, open_jobs);
                    }
                    failed = open_jobs.load(Ordering::SeqCst) != 0;
                    continue;
                }
                Order::Call(job) => *job,
            };
            sgt_control_core::trace_event!("event=batch_start");
            let clean = self.serve(eyes.as_ref(), &mut bench, job, open_jobs);
            failed = !clean && open_jobs.load(Ordering::SeqCst) != 0;
        }
    }

    fn report(&self, job: Job, meta: tools::ReportMeta, open_jobs: &AtomicUsize) {
        sgt_control_core::trace_event!(
            "event=batch_end tool={} status={} finished={} planned={} doubtful={} picture={}",
            trace::tool_name(&job.tool),
            trace::status(&meta.answer),
            meta.answer["finished_steps"].as_u64().unwrap_or(0),
            meta.answer["of"].as_u64().unwrap_or(0),
            super::is_doubtful(&meta.answer),
            meta.view.is_some()
        );
        // Before the session hears of it, as it watches the mouse from then on.
        self.reins.end_request();
        let _ = self.reports.send(Report {
            call: job.call,
            tool: job.tool,
            answer: meta.answer,
            view: meta.view,
            pictures: meta.pictures,
            resolved_targets: meta.resolved_targets,
            from_url: meta.from_url,
            to_url: meta.to_url,
            new_tab: meta.new_tab,
        });
        open_jobs.fetch_sub(1, Ordering::SeqCst);
    }

    fn carry_out(&self, eyes: &Eyes, plan: &Plan, job: &Job) -> RunMeta {
        let count = plan.steps.len();
        let mut run = match self.start_run(eyes, job) {
            Ok(run) => run,
            Err(error) => return RunMeta::failed(count, &Trouble::from(error)),
        };
        run.app = plan.app.as_deref();
        let _at_work = AtWork::begin();
        let mut notes = Vec::new();
        let (finished, trouble) = match run.all(&plan.steps, &mut notes) {
            Err((finished, trouble)) => (finished, Some(trouble)),
            Ok(()) => {
                run.held_buttons.clear();
                let _ = wait_for_rest(run.screen, Patience::PICTURE, |d| self.reins.pause(d));
                let trouble = run.no_surprise(None).err();
                if let Some(Trouble::Problem(reason, _)) = &trouble {
                    sgt_control_core::trace_event!("event=after_steps reason={reason}");
                }
                (count, trouble)
            }
        };
        run.held_buttons.clear();
        RunMeta {
            outcome: Outcome {
                body: answer(finished, count, &notes, trouble.as_ref()),
                pointer_mark: run.last_pointer.get(),
                motion_frames: std::mem::take(&mut run.motion_frames),
            },
            resolved_targets: run.resolved_targets.into_inner(),
        }
    }

    fn start_run<'a>(&'a self, eyes: &'a Eyes, job: &Job) -> Result<Run<'a>> {
        let screen = match lock_unpoisoned(&self.shown).as_ref() {
            Some(shown) => shown.screen,
            None => screen_in_use()?,
        };
        Ok(Run {
            worker: self,
            eyes,
            screen,
            goal: job.goal.clone(),
            rejected_targets: job.rejected_targets.clone(),
            pre_vet_answered: job.pre_vet_answered,
            changes_state: job.changes_state,
            resolved_doubted: job.resolved_doubted,
            resolved_targets: RefCell::new(Vec::new()),
            current_url: eyes.front_url(),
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

    fn record_resolved(&self, info: ResolvedTargetInfo) {
        self.resolved_targets.borrow_mut().push(info);
    }

    fn no_surprise(&mut self, next: Option<&Step>) -> Result<(), Trouble> {
        let now = front();
        let is_new = match (&now, &self.in_front) {
            (Some(now), Some(before)) => !now.is_same(before),
            (now, _) => now.is_some(),
        };
        self.in_front = now;
        let Some(alert) = is_new.then(|| self.eyes.alert(self.screen)).flatten() else {
            return Ok(());
        };
        check_unexpected_dialog(&alert.text, &[], next).or_else(|err| {
            if next
                .and_then(|step| step.target.name.as_deref())
                .is_some_and(|name| alert.has(name))
            {
                Ok(())
            } else {
                Err(err)
            }
        })
    }

    fn is_right_app(&mut self, step: &Step) -> Result<(), Trouble> {
        let Some(app) = self.app.filter(|_| goes_to_the_front(step)) else {
            return Ok(());
        };
        let started = Instant::now();
        loop {
            let Some(window) = front() else {
                return Ok(());
            };
            let is_known = self
                .right_window
                .as_ref()
                .is_some_and(|known| known.is_same(&window));
            if is_known || belongs_to_app(&self.worker.judge, &window.to_summary(), app) {
                self.right_window = Some(window);
                return Ok(());
            }
            while front().is_some_and(|now| now.is_same(&window)) {
                if started.elapsed() >= COMES_WITHIN {
                    return Err(Trouble::Problem(
                        "wrong_app",
                        format!(
                            "no key was pressed: {:?} is in front, not {app}. Bring {app} to the \
                             front first",
                            window.title
                        ),
                    ));
                }
                self.reins().pause(LOOK_AGAIN)?;
            }
        }
    }

    fn all(&mut self, steps: &[Step], notes: &mut Vec<String>) -> Result<(), (usize, Trouble)> {
        self.remember_text(steps);
        for (index, step) in steps.iter().enumerate() {
            let next = steps.get(index + 1);
            self.after_prior_step |= index > 0;
            self.types_on = index > 0 && steps[index - 1].types_on_in(step);
            self.keys_go_on = next.is_some_and(|next| step.keys_go_on_in(next));
            self.is_optional = step.is_optional;
            let done = trace_step(index + 1, step, || {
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
        host::lifecycle::show_action(&step.action);
        match &step.action {
            Action::Click { button, times } => self.click(step, *button, *times),
            Action::Hover => {
                let resolved = self.locate_resolved(&step.target)?;
                self.record_resolved(self.target_info(&resolved));
                let place = click_point(&resolved.spot);
                input::glide_to(place, self.reins())?;
                self.last_pointer.set(Some(place));
                self.reins().pause(HOVER_SETTLE)?;
                Ok(renamed(&step.target, &resolved.spot))
            }
            Action::Switch { on } => self.switch(step, *on),
            Action::Type { text, replace } => self.type_into(step, text, *replace),
            Action::Press { chords, keys } => {
                let vks = chords_to_vks(chords)?;
                if step.target.id.is_some() || step.target.name.is_some() {
                    let resolved = self.locate_resolved(&step.target)?;
                    self.record_resolved(self.target_info(&resolved));
                    self.go_to(&resolved.spot)?;
                    input::click(input::Button::Left, 1, self.reins())?;
                }
                self.keys_keep_other_windows(&vks)?;
                let before = (!self.keys_go_on && keep::shows_itself(chords))
                    .then(|| screen_fine_look(self.screen))
                    .transpose()?;
                input::press_chords(&vks, self.reins())?;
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
            } => {
                let vk_chord = super::keys::chord_to_vks(chord)?;
                self.hold_key(step, &vk_chord, *duration_ms)
            }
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
                let from = self.locate_resolved(&step.target)?;
                let to_res = self.locate_resolved(to)?;
                self.record_resolved(self.target_info(&from));
                self.record_resolved(self.target_info(&to_res));
                self.go_to(&from.spot)?;
                stage::mark(to_res.spot.area, MARK_SECONDS);
                let end = to_res.spot.area.center();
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
                let resolved = self.locate_resolved(&step.target)?;
                self.record_resolved(self.target_info(&resolved));
                stage::mark(resolved.spot.area, POINT_SECONDS);
                Ok(renamed(&step.target, &resolved.spot))
            }
        }
    }

    fn scroll(&self, direction: input::Direction, notches: u32) -> Result<Option<String>, Trouble> {
        let before = screen_fine_look(self.screen)?;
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
        Ok(wait_for_rest(self.screen, patience, |d| {
            self.reins().pause(d)
        })?)
    }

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

    fn arrive(&mut self, patience: Patience) -> Result<(), Trouble> {
        self.screen = screen_in_use()?;
        self.current_url = self.eyes.front_url();
        self.moved_on = true;
        self.rest(patience)
    }
}
