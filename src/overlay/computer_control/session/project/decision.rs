//! Turns the Action Core's answer into the next piece of work.

use anyhow::Result;
use serde_json::{Value, json};

use super::super::search;
use super::Next;
use crate::overlay::computer_control::eyes::Passage;
use crate::overlay::computer_control::hands::{
    Work, clip, command, fs_ops, look, open, playback, system, window_ctl,
};
use crate::overlay::computer_control::race::Cancel;
use crate::overlay::computer_control::steps::batch::Batch;
use crate::overlay::computer_control::{stage, steps};

const MOST_ASKED_CHARS: usize = 300;

/// A tool the core chose, read from its answer.
struct Choice<'a> {
    answer: &'a Value,
    job: String,
    /// False when this one step completes the goal without another look.
    verify_after: bool,
}

/// `record` tells which steps ran already.
pub(super) fn resolve(answer: &Value, record: &str, cancel: &Cancel) -> Next {
    let say = text(answer, "say");
    let said_or_seen = || match say.as_str() {
        "" => text(answer, "seen"),
        say => say.to_string(),
    };
    let is_end = answer["state"] == "done";
    if answer["state"] == "needs_user" {
        return Next::NeedsUser(said_or_seen());
    }
    if is_end && answer["tool"].is_null() {
        return Next::Finished(said_or_seen());
    }
    let tool = answer["tool"].as_str().unwrap_or("do");
    let choice = Choice {
        answer,
        job: text(answer, "job"),
        verify_after: answer["verify_after"]
            .as_bool()
            .unwrap_or(!is_end || tool != "show"),
    };
    let next = match tool {
        "do" => choice.steps(),
        "batch" => choice.batch(),
        "window" => choice.window(),
        "open_url" => choice.open_url(),
        "read" => Ok(choice.read()),
        "look" => look::parse(choice.args("region")).map(|request| {
            choice.act(
                "look",
                Work::Look(request),
                choice.asked("look", "region"),
                true,
            )
        }),
        "run_command" => command::parse(choice.args("command")).map(|request| {
            let summary = choice.asked("run_command", "command");
            choice.act("run_command", Work::Command(request), summary, true)
        }),
        "files" => fs_ops::parse(choice.args("files")).map(|request| {
            let summary = choice.asked("files", "files");
            choice.act("files", Work::Files(request), summary, true)
        }),
        "clipboard" => choice.clipboard(),
        "system" => system::parse(choice.args("system")).map(|request| {
            let summary = format!("system {:?}", request.request);
            choice.act(
                "system",
                Work::System(request),
                summary,
                choice.verify_after,
            )
        }),
        "playback" => playback::parse(choice.args("playback")).map(|request| {
            let summary = choice.asked("playback", "playback");
            choice.act(
                "playback",
                Work::Playback(request),
                summary,
                choice.verify_after,
            )
        }),
        "show" => choice.show(say.clone()),
        "search" => choice.search(cancel),
        other => Err(format!("there is no tool {other:?}")),
    };
    match next {
        // The end came together with a step. One that ran already was only
        // mentioned again. One that never ran still has to, or the words about it
        // would be untrue.
        Ok(Next::Act { ref summary, .. }) if is_end && has_run(record, summary) => {
            Next::Finished(said_or_seen())
        }
        Err(_) if is_end => Next::Finished(said_or_seen()),
        Ok(next) => next,
        Err(problem) => Next::Unusable(format!("{tool}: {problem}")),
    }
}

fn has_run(record: &str, summary: &str) -> bool {
    record.contains(&format!("- {summary} => "))
}

impl Choice<'_> {
    fn args(&self, field: &str) -> &Value {
        self.answer.get(field).unwrap_or(&Value::Null)
    }

    /// The request in the core's own words, so that it knows later what it tried.
    fn asked(&self, tool: &str, field: &str) -> String {
        let args = self.args(field).to_string();
        format!(
            "{tool} {}",
            args.chars().take(MOST_ASKED_CHARS).collect::<String>()
        )
    }

    fn act(&self, tool: &'static str, work: Work, summary: String, verify_after: bool) -> Next {
        Next::Act {
            job: self.job.clone(),
            tool,
            work,
            summary,
            verify_after,
        }
    }

    fn steps(&self) -> Result<Next, String> {
        let mut args = json!({ "steps": self.args("steps") });
        if let Some(app) = self.answer.get("app") {
            args["app"] = app.clone();
        }
        let plan = steps::parse(&args)?;
        let summary = steps::described(&plan.steps);
        Ok(self.act("do", Work::Steps(plan), summary, self.verify_after))
    }

    fn batch(&self) -> Result<Next, String> {
        let batch = Batch::read(self.args("batch"), self.args("app"))?;
        let summary = batch.describe();
        Ok(self.act("batch", Work::Batch(batch), summary, true))
    }

    fn window(&self) -> Result<Next, String> {
        let request = window_ctl::parse(self.args("window"))?;
        let is_query = matches!(request.action, window_ctl::WindowAction::List);
        let summary = format!("window {:?}", request.action);
        let verify_after = is_query || self.verify_after;
        Ok(self.act("window", Work::Window(request), summary, verify_after))
    }

    fn open_url(&self) -> Result<Next, String> {
        let url = open::parse_url(&json!({ "url": self.args("url") }))?;
        let summary = format!("open_url {url}");
        Ok(self.act("open_url", Work::OpenUrl(url), summary, self.verify_after))
    }

    fn read(&self) -> Next {
        let query = Some(text(self.answer, "query")).filter(|query| !query.is_empty());
        let from = self.args("from").as_u64().unwrap_or(0) as usize;
        let summary = match (&query, from) {
            (Some(query), _) => format!("read {query:?}"),
            (None, 0) => "read".to_string(),
            (None, from) => format!("read from {from}"),
        };
        let from = if query.is_some() { 0 } else { from };
        self.act("read", Work::Read(Passage { query, from }), summary, true)
    }

    fn clipboard(&self) -> Result<Next, String> {
        let request = clip::parse(self.args("clipboard"))?;
        let is_read = matches!(request, clip::Request::Read);
        let summary = match is_read {
            true => "clipboard read",
            false => "clipboard write",
        };
        let verify_after = is_read || self.verify_after;
        let work = Work::Clipboard(request);
        Ok(self.act("clipboard", work, summary.to_string(), verify_after))
    }

    fn show(&self, say: String) -> Result<Next, String> {
        let report = stage::show(self.args("show"))?;
        let is_all_there = report["status"] == "done" && report.get("missing").is_none();
        if self.verify_after || !is_all_there {
            return Ok(Next::Note(super::record::entry("show", &report)));
        }
        Ok(Next::Finished(match say.as_str() {
            "" => super::record::result("show", &report),
            _ => say,
        }))
    }

    fn search(&self, cancel: &Cancel) -> Result<Next, String> {
        let query = text(self.answer, "query");
        if query.is_empty() {
            return Err("query is missing".to_string());
        }
        Ok(Next::Note(match search::run(&query, cancel) {
            Ok(found) => format!("- search {query:?} => {found}"),
            Err(error) => format!(
                "- search {query:?} => unavailable ({error:#}). Open a page and read it instead."
            ),
        }))
    }
}

pub(super) fn text(answer: &Value, field: &str) -> String {
    answer[field]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(answer: Value) -> Next {
        resolve(&answer, "", &Cancel::default())
    }

    fn verifies(answer: Value) -> bool {
        match resolved(answer) {
            Next::Act { verify_after, .. } => verify_after,
            _ => panic!("there is something to do"),
        }
    }

    #[test]
    fn an_end_carries_what_was_said_or_else_seen() {
        let done = json!({ "seen": "all there", "state": "done", "say": "It is done." });
        assert!(matches!(resolved(done), Next::Finished(said) if said == "It is done."));
        let blocked = json!({ "seen": "a sign-in page", "state": "needs_user" });
        assert!(matches!(resolved(blocked), Next::NeedsUser(seen) if seen == "a sign-in page"));
    }

    #[test]
    fn an_end_never_hides_a_step_that_did_not_run() {
        let answer = json!({
            "seen": "", "state": "done", "say": "It is paused.",
            "tool": "playback", "playback": { "action": "pause" }
        });
        let Next::Act { summary, .. } = resolved(answer.clone()) else {
            panic!("it never ran");
        };
        let record = format!("- {summary} => done. state: paused");
        let after = resolve(&answer, &record, &Cancel::default());
        assert!(matches!(after, Next::Finished(said) if said == "It is paused."));
        let nothing = json!({ "state": "done", "say": "Over.", "tool": "playback" });
        assert!(matches!(resolved(nothing), Next::Finished(said) if said == "Over."));
    }

    #[test]
    fn a_batch_is_always_looked_at() {
        let batch = json!({
            "rows": [["a"], ["b"]],
            "steps": [{ "action": "type", "text": "{1}" }],
            "after_each": "It is there."
        });
        let answer =
            json!({ "state": "act", "verify_after": false, "tool": "batch", "batch": batch });
        assert!(verifies(answer));
    }

    #[test]
    fn a_list_of_windows_is_always_read() {
        let window = |action: &str| json!({ "state": "act", "verify_after": false, "tool": "window", "window": { "action": action } });
        assert!(!verifies(window("maximize")));
        assert!(verifies(window("list")));
    }

    #[test]
    fn reading_goes_on_where_it_ended_unless_words_are_searched() {
        let read = |answer: Value| match resolved(answer) {
            Next::Act {
                work: Work::Read(passage),
                summary,
                ..
            } => (passage.query, passage.from, summary),
            _ => panic!("it reads"),
        };
        let next = json!({ "state": "act", "tool": "read", "from": 40000 });
        assert_eq!(read(next), (None, 40000, "read from 40000".to_string()));
        let words = json!({ "state": "act", "tool": "read", "from": 9, "query": "a" });
        assert_eq!(
            read(words),
            (Some("a".to_string()), 0, "read \"a\"".to_string())
        );
    }

    #[test]
    fn an_answer_that_cannot_run_names_its_tool() {
        for (tool, answer) in [
            ("do", json!({ "state": "act", "tool": "do", "steps": [] })),
            ("batch", json!({ "state": "act", "tool": "batch" })),
            ("search", json!({ "state": "act", "tool": "search" })),
            ("dance", json!({ "state": "act", "tool": "dance" })),
        ] {
            assert!(
                matches!(resolved(answer), Next::Unusable(problem) if problem.starts_with(tool))
            );
        }
    }
}
