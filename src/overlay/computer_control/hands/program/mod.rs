//! Programs that the brain writes. They run in one open PowerShell with the
//! rights of the user, find what the ones before them left, and call the native
//! functions of the app.
//!
//! ```text
//!  brain ──► code ──► session ◄── pipe ──► kit.ps1 ──► anything on the computer
//!                        └── native calls ──► hands/native
//!  brain ◄── what it printed, and every picture it took
//! ```

mod pipe;
mod session;
mod tree;

use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};

use super::native::{Call, Native, Things};
use super::reins::Reins;
use super::{Picture, Trouble, answer};
use crate::overlay::computer_control::eyes::Eyes;
use crate::overlay::computer_control::trace;
use session::{End, Session};

const TAKES_AT_MOST: u64 = 60;
const LONGEST_SECONDS: u64 = 600;
const MOST_CODE_CHARS: usize = 60_000;
const SHELL_IS_GONE: &str = "the variables and functions of all programs are gone";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) struct Request {
    /// What it is for, in one sentence.
    pub purpose: String,
    pub code: String,
    timeout: Duration,
}

pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Request, String> {
    let text = |field: &str| args[field].as_str().map(str::trim).unwrap_or_default();
    let code = text("code");
    if code.is_empty() {
        return Err("code is missing".to_string());
    }
    if code.chars().count() > MOST_CODE_CHARS {
        return Err(format!("code is longer than {MOST_CODE_CHARS} characters"));
    }
    let seconds = args["timeout_seconds"].as_u64().unwrap_or(TAKES_AT_MOST);
    Ok(Request {
        purpose: text("purpose").to_string(),
        code: code.to_string(),
        timeout: Duration::from_secs(seconds.clamp(1, LONGEST_SECONDS)),
    })
}

/// What came of a program, or of native calls.
pub(super) struct Made {
    pub body: Value,
    pub pictures: Vec<Picture>,
}

/// The open shell and what its programs were told about.
#[derive(Default)]
pub(super) struct Bench {
    session: Option<Session>,
    things: Things,
}

impl Bench {
    pub(super) fn run(&mut self, request: &Request, eyes: Option<&Eyes>, reins: &Reins) -> Made {
        if let Err(why) = reins.check() {
            return Made::without_pictures(answer(0, 1, &[], Some(&Trouble::Stopped(why))));
        }
        let started = Instant::now();
        let mut native = Native {
            eyes,
            reins,
            things: &mut self.things,
            pictures: Vec::new(),
        };
        let session = match open(&mut self.session) {
            Ok(session) => session,
            Err(error) => {
                let problem = format!("no program can run now: {error:#}");
                return Made::without_pictures(json!({ "status": "problem", "problem": problem }));
            }
        };
        let ended = session.run(&request.code, request.timeout, reins, &mut |name, with| {
            native.call(name, with)
        });
        let pictures = std::mem::take(&mut native.pictures);
        let took = started.elapsed();
        let mut body = match ended.how {
            End::Over => json!({ "status": "done" }),
            End::Failed(problem) => {
                json!({ "status": "problem", "problem": format!("it broke off: {problem}") })
            }
            // With "exit" a program ends the shell as well.
            End::Closed(Some(0)) => json!({ "status": "done", "note": SHELL_IS_GONE }),
            End::Closed(code) => json!({
                "status": "problem",
                "problem": "the program ended its shell",
                "exit_code": code,
                "note": SHELL_IS_GONE,
            }),
            End::TimedOut => json!({
                "status": "problem",
                "problem": format!(
                    "it was ended after {} seconds, with everything it had started",
                    request.timeout.as_secs()
                ),
            }),
            End::Stopped(why) => answer(0, 1, &[], Some(&Trouble::Stopped(why))),
        };
        trace::event!(
            "event=program_end status={} faults={} output_chars={} pictures={} duration_ms={}",
            trace::status(&body),
            ended.faults,
            ended.output.chars().count(),
            pictures.len(),
            took.as_millis()
        );
        body["output"] = match ended.output {
            words if words.is_empty() => "nothing".into(),
            words => words.into(),
        };
        if ended.faults > 0 {
            body["errors_on_the_way"] = ended.faults.into();
        }
        body["took_seconds"] = ((took.as_secs_f64() * 10.0).round() / 10.0).into();
        body["program"] = request.code.as_str().into();
        Made { body, pictures }
    }

    /// Native calls one after another, without a program around them.
    pub(super) fn carry_out(&mut self, calls: &[Call], eyes: Option<&Eyes>, reins: &Reins) -> Made {
        let mut native = Native {
            eyes,
            reins,
            things: &mut self.things,
            pictures: Vec::new(),
        };
        let mut results = Vec::new();
        for call in calls {
            match native.call(call.name, &call.with) {
                Ok(reply) => {
                    results.push(reply["value"].clone());
                    if let Some(warning) = reply["warning"].as_str() {
                        results.push(warning.into());
                    }
                }
                Err(problem) => {
                    let stopped = reins.stop_reason().map(Trouble::Stopped);
                    let trouble = stopped.unwrap_or(Trouble::Problem("native_call", problem));
                    return Made::without_pictures(answer(
                        results.len(),
                        calls.len(),
                        &[],
                        Some(&trouble),
                    ));
                }
            }
        }
        Made {
            body: json!({ "status": "done", "result": results }),
            pictures: native.pictures,
        }
    }

    /// The output of a short query for the actions of the system.
    pub(super) fn ask(
        &mut self,
        code: &str,
        within: Duration,
        reins: &Reins,
    ) -> Result<String, Trouble> {
        reins.check()?;
        let session = open(&mut self.session)?;
        let refused = &mut |_: &str, _: &Value| Err("a query calls nothing".to_string());
        let ended = session.run(code, within, reins, refused);
        let failed = |problem: String| Trouble::Problem("query_failed", problem);
        match ended.how {
            End::Over if ended.faults == 0 => Ok(ended.output),
            End::Over => Err(failed(ended.output)),
            End::Failed(problem) => Err(failed(problem)),
            End::Closed(_) | End::TimedOut => Err(failed("Windows did not answer in time".into())),
            End::Stopped(why) => Err(why.into()),
        }
    }
}

impl Made {
    fn without_pictures(body: Value) -> Self {
        Self {
            body,
            pictures: Vec::new(),
        }
    }
}

/// The shell that is open, or a new one when it broke.
fn open(session: &mut Option<Session>) -> Result<&mut Session> {
    if session.as_ref().is_some_and(|session| session.is_broken) {
        *session = None;
    }
    match session {
        Some(session) => Ok(session),
        None => Ok(session.insert(Session::start()?)),
    }
}

#[cfg(test)]
mod tests;
