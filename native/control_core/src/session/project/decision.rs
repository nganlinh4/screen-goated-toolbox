//! Turns the Action Core's answer into the next piece of work.

use std::sync::Arc;

use serde_json::{Value, json};

use super::super::search;
use super::{Next, fingerprint, parsers, record};
use crate::host::{Cancel, HostRuntime, HostStage, HostTransport};
use crate::steps::{self, Batch};
use crate::types::{Passage, Work};

const MOST_ASKED_CHARS: usize = 300;

/// A tool the core chose, read from its answer.
struct Choice<'a> {
    answer: &'a Value,
    job: String,
    /// False when this one step completes the goal without another look.
    verify_after: bool,
}

/// `completed` holds structured fingerprints of steps that already succeeded.
pub(crate) fn resolve(
    transport: &Arc<dyn HostTransport>,
    runtime: &Arc<dyn HostRuntime>,
    stage: &Arc<dyn HostStage>,
    answer: &Value,
    completed: &[u128],
    cancel: &Cancel,
) -> Next {
    let say = text(answer, "say");
    let said_or_seen = || match say.as_str() {
        "" => text(answer, "seen"),
        say => say.to_string(),
    };
    let is_end = answer["state"] == "done";
    if answer["state"] == "needs_user" {
        return Next::NeedsUser(said_or_seen());
    }
    let is_bare_tool = match answer.get("tool") {
        None | Some(Value::Null) => true,
        Some(Value::String(tool)) => matches!(tool.trim(), "" | "none"),
        _ => false,
    };
    if is_end && is_bare_tool {
        return Next::Finished(said_or_seen());
    }
    let tool = answer["tool"].as_str().unwrap_or("do");
    // Enforce the session policy before resolving any tool with immediate effects.
    if runtime.gui_only() && !super::core_schema::GUI_TOOLS.contains(&tool) {
        return Next::Unusable("Only GUI actions and observations are available.".into());
    }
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
        "open_url" => choice.open_url(),
        "read" => Ok(choice.read()),
        "look" => parsers::parse_look(choice.args("region")).map(|request| {
            choice.act(
                "look",
                Work::Look(request),
                choice.asked("look", "region"),
                true,
            )
        }),
        "run_program" => parsers::parse_program(choice.args("program")).map(|(purpose, req)| {
            let summary = format!("run_program {purpose}");
            choice.act("run_program", Work::Program(req), summary, true)
        }),
        "system" => parsers::parse_system_for_platform(
            choice.args("system"),
            &runtime.capabilities().platform,
        )
        .map(|req| {
            let summary = format!("system {:?}", req.action);
            choice.act("system", Work::System(req), summary, choice.verify_after)
        }),
        "playback" => parsers::parse_playback(choice.args("playback")).map(|req| {
            let summary = choice.asked("playback", "playback");
            choice.act(
                "playback",
                Work::Playback(req),
                summary,
                choice.verify_after,
            )
        }),
        "show" => choice.show(stage.as_ref(), say.clone()),
        "search" => choice.search(transport, runtime, cancel),
        other => Err(format!("there is no tool {other:?}")),
    };
    if runtime.gui_only()
        && let Ok(Next::Act { work, .. }) = &next
        && !gui_work(work)
    {
        return Next::Unusable(
            "Use visible controls to navigate. Direct launch is unavailable.".into(),
        );
    }
    match next {
        // The end came together with a step. One that already succeeded with the
        // same structured request was only mentioned again. One that never
        // succeeded still has to run, or the words about it would be untrue.
        Ok(Next::Act {
            ref work,
            tool: act_tool,
            ..
        }) if is_end && completed.contains(&fingerprint::of_work(act_tool, work)) => {
            Next::Finished(said_or_seen())
        }
        Err(_) if is_end && !has_tool_args(answer, tool) => Next::Finished(said_or_seen()),
        Ok(next) => next,
        Err(problem) => Next::Unusable(format!("{tool}: {problem}")),
    }
}

fn gui_work(work: &Work) -> bool {
    use crate::steps::{Action, Passes, Step};
    let allowed = |steps: &[Step]| {
        steps
            .iter()
            .all(|s| !matches!(s.action, Action::Open { .. }))
    };
    match work {
        Work::Steps(plan) => allowed(&plan.steps),
        Work::Batch(batch) => match &batch.passes {
            Passes::Rows(rows) => rows.iter().all(|row| allowed(&row.steps)),
            Passes::Every { steps, .. } => allowed(steps),
        },
        Work::Look(_) | Work::Read(_) => true,
        _ => false,
    }
}

fn has_tool_args(answer: &Value, tool: &str) -> bool {
    let present = |field: &str| answer.get(field).is_some_and(|v| !v.is_null());
    match tool {
        "do" => present("steps") || present("app"),
        "batch" => present("batch") || present("app"),
        "open_url" => present("url"),
        "read" => present("query") || present("from"),
        "look" => present("region"),
        "run_program" => present("program"),
        "system" => present("system"),
        "playback" => present("playback"),
        "show" => present("show"),
        "search" => present("query"),
        _ => true,
    }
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

    fn open_url(&self) -> Result<Next, String> {
        let url = parsers::parse_open_url(&json!({ "url": self.args("url") }))?;
        let summary = format!("open_url {url}");
        Ok(self.act("open_url", Work::OpenUrl(url), summary, self.verify_after))
    }

    fn read(&self) -> Next {
        let query = Some(text(self.answer, "query")).filter(|q| !q.is_empty());
        let from = self.args("from").as_u64().unwrap_or(0) as usize;
        let summary = match (&query, from) {
            (Some(q), _) => format!("read {q:?}"),
            (None, 0) => "read".to_string(),
            (None, f) => format!("read from {f}"),
        };
        let from = if query.is_some() { 0 } else { from };
        self.act("read", Work::Read(Passage { query, from }), summary, true)
    }

    fn show(&self, stage: &dyn HostStage, say: String) -> Result<Next, String> {
        let report = stage
            .draw(self.args("show"))
            .map_err(|e| format!("{e:#}"))?;
        let is_all_there = report["status"] == "done" && report.get("missing").is_none();
        if self.verify_after || !is_all_there {
            return Ok(Next::Note(record::entry("show", &report)));
        }
        Ok(Next::Finished(match say.as_str() {
            "" => record::result("show", &report),
            _ => say,
        }))
    }

    fn search(
        &self,
        transport: &Arc<dyn HostTransport>,
        runtime: &Arc<dyn HostRuntime>,
        cancel: &Cancel,
    ) -> Result<Next, String> {
        let query = text(self.answer, "query");
        if query.is_empty() {
            return Err("query is missing".to_string());
        }
        Ok(Next::Note(
            match search::run(transport, runtime, &query, cancel) {
                Ok(found) => format!("- search {query:?} => {found}"),
                Err(error) => format!(
                    "- search {query:?} => unavailable ({error:#}). Open a page and read it instead."
                ),
            },
        ))
    }
}

pub(crate) fn text(answer: &Value, field: &str) -> String {
    answer[field]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[cfg(test)]
#[path = "decision_round3_tests.rs"]
mod round3_tests;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use anyhow::anyhow;

    use super::*;
    use crate::host::{HostLiveSocket, HttpResponse};
    use crate::types::{HostCapabilities, ModelCatalog};

    struct NoNet;
    impl HostTransport for NoNet {
        fn http_post_json(
            &self,
            _: &str,
            _: &[(String, String)],
            _: &str,
            _: Duration,
            _: &Cancel,
        ) -> anyhow::Result<HttpResponse> {
            Err(anyhow!("offline"))
        }
        fn gemini_generate_stream(
            &self,
            _: &str,
            _: &str,
            _: &Value,
            _: Duration,
            _: &Cancel,
            _: &mut dyn FnMut(&str),
        ) -> anyhow::Result<String> {
            Err(anyhow!("offline"))
        }
        fn open_live_socket(
            &self,
            _: &str,
            _: &str,
            _: &Cancel,
        ) -> anyhow::Result<Box<dyn HostLiveSocket>> {
            Err(anyhow!("offline"))
        }
    }

    struct StubStage;
    impl HostStage for StubStage {
        fn draw(&self, _: &Value) -> anyhow::Result<Value> {
            Ok(json!({ "status": "done" }))
        }
        fn clear(&self, _: &[String]) -> anyhow::Result<()> {
            Ok(())
        }
        fn active_summary(&self) -> Option<String> {
            None
        }
    }

    struct StubRuntime {
        gui: bool,
        caps: HostCapabilities,
        catalog: ModelCatalog,
    }
    impl HostRuntime for StubRuntime {
        fn gui_only(&self) -> bool {
            self.gui
        }
        fn capabilities(&self) -> &HostCapabilities {
            &self.caps
        }
        fn catalog(&self) -> &ModelCatalog {
            &self.catalog
        }
        fn api_key(&self, _: &str) -> Option<String> {
            None
        }
        fn ui_language(&self) -> String {
            "en".into()
        }
        fn log(&self, _: &str) {}
    }

    fn resolved(answer: Value, completed: &[u128]) -> Next {
        resolve_for(answer, completed, false)
    }

    fn resolve_for(answer: Value, completed: &[u128], gui: bool) -> Next {
        let transport: Arc<dyn HostTransport> = Arc::new(NoNet);
        let runtime: Arc<dyn HostRuntime> = Arc::new(StubRuntime {
            gui,
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
        });
        let stage: Arc<dyn HostStage> = Arc::new(StubStage);
        resolve(
            &transport,
            &runtime,
            &stage,
            &answer,
            completed,
            &Cancel::new(),
        )
    }

    #[test]
    fn gui_session_rejects_programs_and_direct_launches_even_if_schema_is_ignored() {
        for tool in [
            "run_program",
            "native",
            "system",
            "playback",
            "search",
            "open_url",
            "show",
        ] {
            assert!(matches!(
                resolve_for(json!({"state":"act","tool":tool}), &[], true),
                Next::Unusable(_)
            ));
        }
        let answer = json!({"state":"act","tool":"do","steps":[{"action":"open","text":"A"}]});
        assert!(matches!(resolved(answer.clone(), &[]), Next::Act { .. }));
        assert!(matches!(resolve_for(answer, &[], true), Next::Unusable(_)));
        let step =
            json!({"state":"act","tool":"do","steps":[{"action":"switch_to","text":"@w1.1"}]});
        assert!(matches!(resolve_for(step, &[], true), Next::Act { .. }));
    }

    fn verifies(answer: Value) -> bool {
        match resolved(answer, &[]) {
            Next::Act { verify_after, .. } => verify_after,
            _ => panic!("there is something to do"),
        }
    }

    #[test]
    fn an_end_carries_what_was_said_or_else_seen() {
        let done = json!({ "seen": "all there", "state": "done", "say": "It is done." });
        assert!(matches!(resolved(done, &[]), Next::Finished(said) if said == "It is done."));
        let blocked = json!({ "seen": "a sign-in page", "state": "needs_user" });
        assert!(
            matches!(resolved(blocked, &[]), Next::NeedsUser(seen) if seen == "a sign-in page")
        );
    }

    #[test]
    fn an_end_never_hides_a_step_that_did_not_run() {
        let answer = json!({
            "seen": "", "state": "done", "say": "It is paused.",
            "tool": "playback", "playback": { "action": "pause" }
        });
        let Next::Act { tool, work, .. } = resolved(answer.clone(), &[]) else {
            panic!("it never ran");
        };
        let fp = fingerprint::of_work(tool, &work);
        let after = resolved(answer, &[fp]);
        assert!(matches!(after, Next::Finished(said) if said == "It is paused."));
        let nothing = json!({ "state": "done", "say": "Over.", "tool": "playback" });
        assert!(matches!(resolved(nothing, &[]), Next::Finished(said) if said == "Over."));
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
    fn what_a_program_printed_is_always_read() {
        let program = json!({ "purpose": "add", "code": "3 + 4" });
        let answer = json!({
            "state": "act", "verify_after": false, "tool": "run_program", "program": program
        });
        assert!(verifies(answer));
        let empty = json!({ "state": "act", "tool": "run_program", "program": { "code": " " } });
        assert!(matches!(resolved(empty, &[]), Next::Unusable(_)));
    }

    #[test]
    fn reading_goes_on_where_it_ended_unless_words_are_searched() {
        let read = |answer: Value| match resolved(answer, &[]) {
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
                matches!(resolved(answer, &[]), Next::Unusable(problem) if problem.starts_with(tool))
            );
        }
    }
}
