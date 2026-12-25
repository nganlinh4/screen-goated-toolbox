//! Did a pass go wrong? The judge looks at every one of them, beside the work.

use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::Result;

use super::super::{Run, Trouble};
use crate::overlay::computer_control::judge::Evidence;
use crate::overlay::computer_control::trace;

const WENT_WRONG: &str = "The steps were carried out for one thing of many, and the same steps come \
    next for another thing. Does the picture show that something went wrong or is in the way: an \
    error, a refusal, a question that waits for an answer, another page than expected, or words in \
    the wrong place? A picture that merely shows nothing special is no.";
/// Measured on 24 drawn ends of a pass: the twelve that had worked scored 0.42
/// at most, the twelve that had not 0.92 or more.
const WRONG_FROM: f64 = 0.7;
const ANSWER_WITHIN: Duration = Duration::from_secs(3);
/// The judge keeps its time itself; this is for a connection that does not.
const GIVE_UP_AFTER: Duration = Duration::from_millis(3_500);
const LISTEN: Duration = Duration::from_millis(30);

#[derive(Default)]
pub(super) struct Checks {
    open: Option<Check>,
    pub(super) unanswered: usize,
}

struct Check {
    number: usize,
    label: String,
    answer: Receiver<Result<[f64; 1]>>,
    since: Instant,
}

impl Checks {
    /// The first pass shows whether the plan is any good, so its check is
    /// waited for. Later ones are heard one pass after.
    pub(super) fn begin(
        &mut self,
        run: &Run,
        number: usize,
        label: &str,
        ran: &str,
        expected: &str,
    ) -> Result<(), Trouble> {
        let picture = run.screen.picture()?;
        let words = format!(
            "Steps that were carried out just now, with their report: {ran}\nWhat should be plain \
             to see afterwards: {expected}"
        );
        let judge = run.worker.judge.clone();
        let (sender, answer) = channel();
        trace::spawn(move || {
            let evidence = Evidence::default().picture(&picture).text(&words);
            let _ = sender.send(judge.ask(evidence, [WENT_WRONG], ANSWER_WITHIN));
        });
        let check = Check {
            number,
            label: label.to_string(),
            answer,
            since: Instant::now(),
        };
        let before = self.open.replace(check);
        match before {
            Some(before) => self.settle(run, before),
            None => self.finish(run),
        }
    }

    pub(super) fn finish(&mut self, run: &Run) -> Result<(), Trouble> {
        match self.open.take() {
            Some(check) => self.settle(run, check),
            None => Ok(()),
        }
    }

    fn settle(&mut self, run: &Run, check: Check) -> Result<(), Trouble> {
        let answer = loop {
            run.reins().check()?;
            match check.answer.recv_timeout(LISTEN) {
                Ok(answer) => break answer.ok(),
                Err(RecvTimeoutError::Timeout) if check.since.elapsed() < GIVE_UP_AFTER => {}
                Err(_) => break None,
            }
        };
        let Some([wrong]) = answer else {
            self.unanswered += 1;
            return Ok(());
        };
        trace::event!("event=pass_check number={} wrong={wrong:.2}", check.number);
        if wrong < WRONG_FROM {
            return Ok(());
        }
        Err(Trouble::Problem(
            "pass_went_wrong",
            format!(
                "after pass {} ({}) the screen showed that something went wrong or was in the way. \
                 Look at what became of it before anything else",
                check.number, check.label
            ),
        ))
    }
}
