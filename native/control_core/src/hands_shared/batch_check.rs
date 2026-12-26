//! Did a pass go wrong? The judge looks at every one of them, beside the work.

use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::host::Cancel;
use crate::judge::{Evidence, Judge};
use crate::types::{Stopped, Trouble};
use crate::{trace, trace_event};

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

/// Structured outcome of checking a single completed batch pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassCheckOutcome {
    Ok,
    Problem(String),
    Stopped(Stopped),
    Unchecked(String),
}

/// Pipelines one background screen check behind the active batch pass.
#[derive(Default)]
pub struct PassChecks {
    open: Option<Check>,
    pub unanswered: usize,
}

struct Check {
    number: usize,
    label: String,
    answer: Receiver<Result<[f64; 1]>>,
    since: Instant,
    cancel: Cancel,
}

/// Metadata describing one executed batch pass for background verification.
#[derive(Clone, Copy, Debug)]
pub struct PassObservation<'a> {
    pub number: usize,
    pub label: &'a str,
    pub ran: &'a str,
    pub expected: &'a str,
}

fn format_pass_words(pass: PassObservation<'_>) -> String {
    format!(
        "Steps that were carried out just now, with their report: {}\nWhat should be plain \
         to see afterwards: {}",
        pass.ran, pass.expected
    )
}

fn pass_problem_message(number: usize, label: &str) -> String {
    format!(
        "after pass {number} ({label}) the screen showed that something went wrong or was in the \
         way. Look at what became of it before anything else"
    )
}

fn classify_pass_score(number: usize, label: &str, wrong: f64) -> PassCheckOutcome {
    trace_event!("event=pass_check number={number} wrong={wrong:.2}");
    if wrong < WRONG_FROM {
        PassCheckOutcome::Ok
    } else {
        PassCheckOutcome::Problem(pass_problem_message(number, label))
    }
}

/// Synchronously ask Decision 2 whether a single completed batch pass went wrong,
/// cancelling the in-flight judge request immediately if `check` reports a stop.
pub fn ask_pass(
    judge: &Judge,
    picture: &[u8],
    pass: PassObservation<'_>,
    check: impl Fn() -> Result<(), Trouble>,
) -> PassCheckOutcome {
    match check() {
        Ok(()) => {}
        Err(Trouble::Stopped(why)) => return PassCheckOutcome::Stopped(why),
        Err(Trouble::Problem(_, msg)) => return PassCheckOutcome::Unchecked(msg),
    }
    if picture.is_empty() {
        return PassCheckOutcome::Unchecked("no post-pass picture was captured".to_string());
    }
    let words = format_pass_words(pass);
    let cancel = Cancel::new();
    let judge = judge.with_cancel(cancel.clone());
    let picture = picture.to_vec();
    let (sender, answer) = channel();
    trace::spawn(move || {
        let evidence = Evidence::default().picture(&picture).text(&words);
        let _ = sender.send(judge.ask(evidence, [WENT_WRONG], ANSWER_WITHIN));
    });
    let since = Instant::now();
    loop {
        match check() {
            Ok(()) => {}
            Err(Trouble::Stopped(why)) => {
                cancel.set();
                return PassCheckOutcome::Stopped(why);
            }
            Err(Trouble::Problem(_, msg)) => {
                cancel.set();
                return PassCheckOutcome::Unchecked(msg);
            }
        }
        match answer.recv_timeout(LISTEN) {
            Ok(Ok([wrong])) => return classify_pass_score(pass.number, pass.label, wrong),
            Ok(Err(error)) => {
                return PassCheckOutcome::Unchecked(format!("batch pass check failed: {error:#}"));
            }
            Err(RecvTimeoutError::Timeout) if since.elapsed() < GIVE_UP_AFTER => {}
            Err(RecvTimeoutError::Timeout) => {
                cancel.set();
                return PassCheckOutcome::Unchecked("batch pass check timed out".to_string());
            }
            Err(RecvTimeoutError::Disconnected) => {
                return PassCheckOutcome::Unchecked("batch pass check gave no answer".to_string());
            }
        }
    }
}

impl PassChecks {
    /// The first pass shows whether the plan is any good, so its check is
    /// waited for. Later ones are heard one pass after.
    pub fn begin(
        &mut self,
        judge: &Judge,
        picture: Vec<u8>,
        pass: PassObservation<'_>,
        check: impl Fn() -> Result<(), Trouble>,
    ) -> Result<(), Trouble> {
        let words = format_pass_words(pass);
        let cancel = Cancel::new();
        let judge = judge.with_cancel(cancel.clone());
        let (sender, answer) = channel();
        trace::spawn(move || {
            let evidence = Evidence::default().picture(&picture).text(&words);
            let _ = sender.send(judge.ask(evidence, [WENT_WRONG], ANSWER_WITHIN));
        });
        let pending = Check {
            number: pass.number,
            label: pass.label.to_string(),
            answer,
            since: Instant::now(),
            cancel,
        };
        match self.open.replace(pending) {
            Some(before) => self.settle(before, check),
            None => self.finish(check),
        }
    }

    pub fn finish(&mut self, check: impl Fn() -> Result<(), Trouble>) -> Result<(), Trouble> {
        match self.open.take() {
            Some(pending) => self.settle(pending, check),
            None => Ok(()),
        }
    }

    fn settle(
        &mut self,
        pending: Check,
        check: impl Fn() -> Result<(), Trouble>,
    ) -> Result<(), Trouble> {
        let answer = loop {
            if let Err(trouble) = check() {
                pending.cancel.set();
                return Err(trouble);
            }
            match pending.answer.recv_timeout(LISTEN) {
                Ok(answer) => break answer.ok(),
                Err(RecvTimeoutError::Timeout) if pending.since.elapsed() < GIVE_UP_AFTER => {}
                Err(_) => {
                    pending.cancel.set();
                    break None;
                }
            }
        };
        let Some([wrong]) = answer else {
            self.unanswered += 1;
            return Ok(());
        };
        match classify_pass_score(pending.number, &pending.label, wrong) {
            PassCheckOutcome::Ok => Ok(()),
            PassCheckOutcome::Problem(message) => Err(Trouble::Problem("pass_went_wrong", message)),
            PassCheckOutcome::Stopped(why) => Err(Trouble::Stopped(why)),
            PassCheckOutcome::Unchecked(_) => {
                self.unanswered += 1;
                Ok(())
            }
        }
    }
}
