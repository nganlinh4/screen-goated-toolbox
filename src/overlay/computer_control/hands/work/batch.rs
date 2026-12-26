//! The same steps for many things, one pass each, without anyone who thinks
//! looking on. What goes wrong once would go wrong every time, so every pass is
//! checked, and the first bad one ends it all.
//!
//! ```text
//!  row or control ──► pass: steps ──► at rest ──► judge: did it go wrong?
//!        ▲                                          │ meanwhile the next one
//!        └──────────── scroll on, next ◄────────────┘ (the first one waits)
//! ```

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sgt_control_core::eyes_shared::{One, Which};
use sgt_control_core::hands_shared::{Ledger, PassChecks, PassObservation, Turn};
use sgt_control_core::steps::batch::{Batch, Pass, Passes, called};
use sgt_control_core::steps::described;
use sgt_control_core::types::Outcome;

use super::super::input::Direction;
use super::super::is_doubtful;
use super::motion::AtWork;
use super::parting::AtStart;
use super::{Patience, Run, RunMeta, Step, Trouble, Worker, answer, front, stage, wait_for_rest};
use crate::overlay::computer_control::eyes::{Eyes, screen_fine_look, screen_picture};
use crate::win_raii::lock_unpoisoned;

const LONGEST: Duration = Duration::from_secs(15 * 60);
/// Passes in a row that only did things which changed nothing.
const MOST_IDLE: usize = 2;
const NOTCHES_ON: u32 = 5;
/// Views in a row without one more of them.
const MOST_EMPTY_VIEWS: usize = 8;
/// Many lists load more once their end is in view.
const MORE_COMES_WITHIN: Duration = Duration::from_millis(1500);
/// A list that was left comes back entry by entry.
const COMES_BACK_WITHIN: Duration = Duration::from_secs(5);
const TOOK_TOO_LONG: &str = "it took too long; there may be more";
/// All notes, with the texts that were read, have to fit into one report.
const NOTES_CHARS: usize = 12_000;
const LABELS_CHARS: usize = 2_400;
/// The judge looks at the picture; the report only says what ran.
const JUDGED_CHARS: usize = 1_000;

static PROGRESS: Mutex<Option<String>> = Mutex::new(None);

/// How far the batch that runs now has come.
pub(in crate::overlay::computer_control) fn progress() -> Option<String> {
    lock_unpoisoned(&PROGRESS).clone()
}

#[derive(Default)]
struct Tally {
    planned: Option<usize>,
    done: Vec<String>,
    notes: Vec<String>,
    idle: usize,
    checks: PassChecks,
}

impl Tally {
    fn told(self, ended: Result<&str, Trouble>) -> Value {
        let trouble = ended.as_ref().err();
        let mut body = answer(0, 0, &fitting(self.notes, NOTES_CHARS), trouble);
        if let Some(fields) = body.as_object_mut() {
            fields.retain(|name, _| name != "finished_steps" && name != "of");
        }
        body["finished_passes"] = self.done.len().into();
        if let Some(planned) = self.planned {
            body["of"] = planned.into();
        }
        if let Ok(why) = ended {
            body["ended"] = why.into();
        }
        if !self.done.is_empty() {
            body["done_for"] = json!(fitting(self.done, LABELS_CHARS));
        }
        if self.checks.unanswered > 0 {
            body["passes_nobody_could_check"] = self.checks.unanswered.into();
        }
        body
    }
}

impl Worker {
    pub(super) fn carry_out_batch(&self, eyes: &Eyes, batch: &Batch, job: &super::Job) -> RunMeta {
        let mut run = match self.start_run(eyes, job) {
            Ok(run) => run,
            Err(error) => return RunMeta::failed(0, &Trouble::from(error)),
        };
        run.app = batch.app.as_deref();
        let _at_work = AtWork::begin();
        let mut tally = Tally::default();
        let mut ended = match &batch.passes {
            Passes::Rows(passes) => {
                tally.planned = Some(passes.len());
                run.rows(passes, batch, &mut tally)
            }
            Passes::Every { which, steps, most } => {
                run.every(which, steps, *most, batch, &mut tally)
            }
        };
        if ended.is_ok()
            && let Err(trouble) = tally.checks.finish(|| Ok(run.reins().check()?))
        {
            ended = Err(trouble);
        }
        *lock_unpoisoned(&PROGRESS) = None;
        stage::job_count(None);
        run.held_buttons.clear();
        let _ = wait_for_rest(run.screen, Patience::PICTURE, |d| self.reins.pause(d));
        sgt_control_core::trace_event!(
            "event=batch_passes done={} planned={:?} ok={}",
            tally.done.len(),
            tally.planned,
            ended.is_ok()
        );
        RunMeta {
            outcome: Outcome {
                body: tally.told(ended),
                pointer_mark: run.last_pointer.get(),
                motion_frames: std::mem::take(&mut run.motion_frames),
            },
            resolved_targets: run.resolved_targets.into_inner(),
        }
    }
}

/// Cuts the longest, and only as far as it takes for all to have a place.
fn fitting(mut texts: Vec<String>, room: usize) -> Vec<String> {
    let lengths: Vec<usize> = texts.iter().map(|text| text.chars().count()).collect();
    let needed = |most: usize| {
        lengths
            .iter()
            .map(|&length| length.min(most))
            .sum::<usize>()
    };
    let (mut fits, mut too_much) = (0, lengths.iter().max().map_or(1, |longest| longest + 1));
    while too_much - fits > 1 {
        let middle = usize::midpoint(fits, too_much);
        match needed(middle) <= room {
            true => fits = middle,
            false => too_much = middle,
        }
    }
    for (text, length) in texts.iter_mut().zip(lengths) {
        if length > fits {
            *text = text.chars().take(fits.saturating_sub(1)).collect();
            text.push('…');
        }
    }
    texts
}

impl Run<'_> {
    fn pass(
        &mut self,
        steps: &[Step],
        label: &str,
        batch: &Batch,
        tally: &mut Tally,
    ) -> Result<(), Trouble> {
        let number = tally.done.len() + 1;
        let (planned, count) = match tally.planned {
            Some(all) => (format!(" of {all}"), format!("{number} / {all}")),
            None => (String::new(), number.to_string()),
        };
        *lock_unpoisoned(&PROGRESS) = Some(format!("pass {number}{planned}, for {label:?}"));
        stage::job_count(Some(&count));
        sgt_control_core::trace_event!("event=pass number={number}");
        self.begin_pass(number, matches!(batch.passes, Passes::Every { .. }));
        let before = screen_fine_look(self.screen)?;
        let mut notes = Vec::new();
        let ended = self.all(steps, &mut notes);
        let is_idle = is_doubtful(&json!({ "notes": notes }))
            && !screen_fine_look(self.screen)?.shows_more_than(&before);
        let report = notes.join("; ");
        let place = |note: String| format!("pass {number} ({label}), {note}");
        tally.notes.extend(notes.into_iter().map(place));
        ended.map_err(|(at, trouble)| within(trouble, &place(format!("step {}", at + 1))))?;
        self.no_surprise(None)
            .map_err(|trouble| within(trouble, &place("at its end".to_string())))?;
        tally.idle = if is_idle { tally.idle + 1 } else { 0 };
        if tally.idle >= MOST_IDLE {
            return Err(Trouble::Problem(
                "nothing_changes",
                format!("the last {MOST_IDLE} passes changed nothing on the screen"),
            ));
        }
        let ran = format!("{} => {report}", described(&self.with_names(steps)));
        let ran: String = ran.chars().take(JUDGED_CHARS).collect();
        tally.done.push(label.to_string());
        let picture = screen_picture(self.screen)?;
        tally.checks.begin(
            &self.worker.judge,
            picture,
            PassObservation {
                number,
                label,
                ran: &ran,
                expected: &batch.after_each,
            },
            || Ok(self.reins().check()?),
        )
    }

    /// Every pass begins like a request of its own, only that the screen may
    /// still be on its way.
    fn begin_pass(&mut self, number: usize, is_other_place: bool) {
        self.moved_on = number > 1 && is_other_place;
        self.after_prior_step = number > 1;
        self.in_front = front();
        self.at_start = AtStart::now();
        self.last_tab_window = None;
    }

    fn with_names(&self, steps: &[Step]) -> Vec<Step> {
        let mut steps = steps.to_vec();
        for step in &mut steps {
            if let Some(one) = self.it.as_ref().filter(|_| step.target.is_it()) {
                step.target.name = Some(one.label());
            }
        }
        steps
    }

    fn rows(
        &mut self,
        passes: &[Pass],
        batch: &Batch,
        tally: &mut Tally,
    ) -> Result<&'static str, Trouble> {
        let started = Instant::now();
        for pass in passes {
            if started.elapsed() >= LONGEST {
                return Ok(TOOK_TOO_LONG);
            }
            self.pass(&pass.steps, &pass.label, batch, tally)?;
        }
        Ok("every row had its pass")
    }

    /// Those in view, once a list that was left has come back.
    fn those_in_view(&self, which: &Which, ledger: &Ledger) -> Result<Vec<One>, Trouble> {
        let started = Instant::now();
        loop {
            let now = self.eyes.every(self.screen, which);
            if ledger.is_back(&now) || started.elapsed() >= COMES_BACK_WITHIN {
                return Ok(now);
            }
            self.reins().pause(super::LOOK_AGAIN)?;
        }
    }

    fn every(
        &mut self,
        which: &Which,
        steps: &[Step],
        most: usize,
        batch: &Batch,
        tally: &mut Tally,
    ) -> Result<&'static str, Trouble> {
        let started = Instant::now();
        let mut ledger = Ledger::default();
        let mut empty_views = 0;
        loop {
            self.reins().check()?;
            if tally.done.len() >= most {
                return Ok("the most passes that were asked for are done; there may be more");
            }
            if started.elapsed() >= LONGEST {
                return Ok(TOOK_TOO_LONG);
            }
            let now = self.those_in_view(which, &ledger)?;
            ledger.meet(&now, || self.eyes.keeps_marks(self.screen, which));
            let one = match ledger.turn(&now) {
                Turn::Next(left) => left.into_iter().find(|one| self.eyes.is_exposed(one)),
                Turn::NoneLeft => None,
                Turn::Unclear => {
                    return Err(Trouble::Problem(
                        "unclear_which_are_done",
                        "the list was made anew and its entries are all called the same, so nobody \
                         can tell which are done. Look at it, and use rows with other names"
                            .to_string(),
                    ));
                }
            };
            if let Some(one) = one {
                empty_views = 0;
                ledger.begin(&one, &now);
                let label = one.label();
                self.it = Some(one);
                self.pass(steps, &label, batch, tally)?;
                continue;
            }
            empty_views += 1;
            let is_over = empty_views > MOST_EMPTY_VIEWS || !self.scroll_on(ledger.latest())?;
            ledger.scrolled();
            if is_over && tally.done.is_empty() {
                return Err(Trouble::Problem(
                    "target_missing",
                    format!(
                        "there is no {} that can be used, from here down. See the names in the \
                         screen notes, or give rows",
                        called(which)
                    ),
                ));
            }
            if is_over {
                return Ok("none is left from the place it began down to the end");
            }
        }
    }

    fn scroll_on(&self, latest: Option<&One>) -> Result<bool, Trouble> {
        let is_safe = |one: &&One| {
            !matches!(
                one.spot.kind.as_str(),
                "dropdown" | "slider" | "number field" | "text field"
            )
        };
        let place = latest
            .filter(is_safe)
            .map(|one| one.spot.area.center())
            .filter(|place| self.screen.area.contains(*place))
            .or_else(|| front().map(|window| window.area.center()));
        if let Some(place) = place {
            super::input::glide_to(place, self.reins())?;
        }
        let before = screen_fine_look(self.screen)?;
        self.scroll(Direction::Down, NOTCHES_ON)?;
        let started = Instant::now();
        while !screen_fine_look(self.screen)?.shows_more_than(&before) {
            if started.elapsed() >= MORE_COMES_WITHIN {
                return Ok(false);
            }
            self.reins().pause(super::LOOK_AGAIN)?;
        }
        Ok(true)
    }
}

fn within(trouble: Trouble, place: &str) -> Trouble {
    match trouble {
        Trouble::Problem(reason, what) => Trouble::Problem(reason, format!("{place}: {what}")),
        stopped => stopped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgt_control_core::types::Stopped;

    fn tally(done: &[&str]) -> Tally {
        Tally {
            planned: Some(5),
            done: done.iter().map(ToString::to_string).collect(),
            ..Tally::default()
        }
    }

    #[test]
    fn a_report_says_who_had_a_pass_and_why_it_ended() {
        let trouble = Trouble::Problem("target_missing", "nothing is called that".to_string());
        let told = tally(&["Ada", "Bo"]).told(Err(within(trouble, "pass 3 (Cy), step 2")));
        assert_eq!(
            (&told["status"], &told["finished_passes"]),
            (&json!("problem"), &json!(2))
        );
        assert_eq!(
            told["problem"],
            "pass 3 (Cy), step 2: nothing is called that"
        );
        assert_eq!(
            (&told["of"], &told["done_for"]),
            (&json!(5), &json!(["Ada", "Bo"]))
        );
        let stopped = tally(&["Ada"]).told(Err(Trouble::Stopped(Stopped::EscapePressed)));
        assert_eq!(stopped["status"], "stopped");
        assert_eq!(stopped["done_for"], json!(["Ada"]));
        let done = tally(&[]).told(Ok("none is left"));
        assert_eq!(
            (&done["status"], &done["ended"]),
            (&json!("done"), &json!("none is left"))
        );
    }

    #[test]
    fn only_the_longest_texts_are_cut_to_fit() {
        let texts = |lengths: &[usize]| lengths.iter().map(|&n| "a".repeat(n)).collect();
        let lengths = |texts: Vec<String>| -> Vec<usize> {
            texts.iter().map(|text| text.chars().count()).collect()
        };
        assert_eq!(lengths(fitting(texts(&[5, 90, 40]), 65)), [5, 30, 30]);
        assert_eq!(lengths(fitting(texts(&[5, 90, 40]), 135)), [5, 90, 40]);
        assert_eq!(fitting(Vec::new(), 9), Vec::<String>::new());
    }
}
