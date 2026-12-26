use std::sync::Arc;

use serde_json::{Value, json};

use super::super::fingerprint::MutationScope;
use super::stubs::{sample_view, stub_host};
use super::{Next, decision, rehearse};
use crate::host::{Cancel, HostRuntime, HostStage};
use crate::steps;
use crate::types::{HostCapabilities, LookRequest, ModelCatalog, SystemRequest, Work};

struct PlatformRuntime {
    caps: HostCapabilities,
    catalog: ModelCatalog,
}
impl HostRuntime for PlatformRuntime {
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

fn resolve_for(platform: &str, answer: Value, completed: &[u128]) -> Next {
    let host = stub_host();
    let runtime: Arc<dyn HostRuntime> = Arc::new(PlatformRuntime {
        caps: HostCapabilities {
            platform: platform.to_string(),
            ..HostCapabilities::default()
        },
        catalog: ModelCatalog::default(),
    });
    let stage: Arc<dyn HostStage> = Arc::new(StubStage);
    decision::resolve(
        &host.transport,
        &runtime,
        &stage,
        &answer,
        completed,
        &Cancel::new(),
    )
}

fn copy_step_act() -> anyhow::Result<Next> {
    let args = json!({ "steps": [{ "action": "press", "text": "ctrl+c" }] });
    let plan = steps::parse(&args).map_err(anyhow::Error::msg)?;
    let summary = steps::described(&plan.steps);
    Ok(Next::Act {
        job: "Copy".to_string(),
        tool: "do",
        work: Work::Steps(plan),
        summary,
        verify_after: true,
    })
}

fn copy_step_terminal() -> Value {
    json!({
        "seen": "",
        "state": "done",
        "say": "Copied.",
        "tool": "do",
        "steps": [{ "action": "press", "text": "ctrl+c" }]
    })
}

fn clipboard_act(text: &str) -> anyhow::Result<Next> {
    Ok(Next::Act {
        job: "Clipboard".to_string(),
        tool: "system",
        work: Work::System(SystemRequest {
            action: "clipboard_set".to_string(),
            args: json!({
                "request": "clipboard_set",
                "action_id": "clipboard_set",
                "text": text,
            }),
        }),
        summary: "system \"clipboard_set\"".to_string(),
        verify_after: true,
    })
}

fn volume_act(value: i64) -> anyhow::Result<Next> {
    Ok(Next::Act {
        job: "Volume".to_string(),
        tool: "system",
        work: Work::System(SystemRequest {
            action: "volume_set".to_string(),
            args: json!({
                "request": "volume_set",
                "action_id": "volume_set",
                "value": value,
            }),
        }),
        summary: "system \"volume_set\"".to_string(),
        verify_after: true,
    })
}

fn volume_terminal(value: i64) -> Value {
    json!({
        "seen": "",
        "state": "done",
        "say": "Volume updated.",
        "tool": "system",
        "system": {
            "request": "volume_set",
            "action_id": "volume_set",
            "value": value,
        }
    })
}

fn done() -> Value {
    json!({ "status": "done" })
}

#[test]
fn round5_f5_specific_clipboard_write_invalidates_earlier_broad_do_copy() {
    let mut job = rehearse(vec![copy_step_act(), clipboard_act("replacement")]);
    job.act();
    job.report(done(), Some(sample_view(200)));
    job.act();
    let after_copy = job.round(1).completed_fingerprints.clone();
    for platform in ["windows", "android"] {
        assert!(
            matches!(
                resolve_for(platform, copy_step_terminal(), &after_copy),
                Next::Finished(ref s) if s == "Copied."
            ),
            "{platform}: immediate repeat of succeeded do copy should suppress"
        );
    }

    job.report(done(), None);
    job.told();
    let after_overwrite = job.round(2).completed_fingerprints.clone();
    for platform in ["windows", "android"] {
        let out = resolve_for(platform, copy_step_terminal(), &after_overwrite);
        assert!(
            matches!(out, Next::Act { tool: "do", .. }),
            "{platform}: later clipboard_set must invalidate earlier broad do copy"
        );
    }

    assert!(MutationScope::Broad.invalidated_by(MutationScope::Clipboard));
    assert!(MutationScope::Clipboard.invalidated_by(MutationScope::Broad));
    assert!(!MutationScope::Broad.invalidated_by(MutationScope::ReadOnly));
    assert!(MutationScope::ReadOnly.invalidated_by(MutationScope::Broad));

    // Uncertain/failed later specific write also invalidates the earlier broad operation.
    let mut uncertain = rehearse(vec![copy_step_act(), clipboard_act("replacement")]);
    uncertain.act();
    uncertain.report(done(), Some(sample_view(200)));
    uncertain.act();
    uncertain.report(json!({ "status": "problem", "problem": "timeout" }), None);
    uncertain.told();
    let after_uncertain = uncertain.round(2).completed_fingerprints.clone();
    for platform in ["windows", "android"] {
        let out = resolve_for(platform, copy_step_terminal(), &after_uncertain);
        assert!(
            matches!(out, Next::Act { tool: "do", .. }),
            "{platform}: uncertain later clipboard_set must invalidate earlier broad do copy"
        );
    }
}

#[test]
fn round5_f5_specific_write_preserves_unrelated_earlier_known_scope_and_readonly_interleaving() {
    // Unrelated known scopes remain valid across each other.
    let mut unrelated = rehearse(vec![volume_act(40), clipboard_act("note")]);
    unrelated.act();
    unrelated.report(done(), None);
    unrelated.act();
    unrelated.report(done(), None);
    unrelated.told();
    let after_unrelated = unrelated.round(2).completed_fingerprints.clone();
    for platform in ["windows", "android"] {
        assert!(
            matches!(
                resolve_for(platform, volume_terminal(40), &after_unrelated),
                Next::Finished(ref s) if s == "Volume updated."
            ),
            "{platform}: clipboard_set must not invalidate unrelated volume_set"
        );
    }

    // Read-only interleaving keeps an earlier broad do copy valid.
    let look_act = Ok(Next::Act {
        job: "Look".to_string(),
        tool: "look",
        work: Work::Look(LookRequest::default()),
        summary: "look {}".to_string(),
        verify_after: true,
    });
    let mut readonly = rehearse(vec![copy_step_act(), look_act]);
    readonly.act();
    readonly.report(done(), Some(sample_view(200)));
    readonly.act();
    readonly.report(done(), Some(sample_view(200)));
    readonly.told();
    let after_look = readonly.round(2).completed_fingerprints.clone();
    for platform in ["windows", "android"] {
        assert!(
            matches!(
                resolve_for(platform, copy_step_terminal(), &after_look),
                Next::Finished(ref s) if s == "Copied."
            ),
            "{platform}: read-only look must not invalidate earlier broad do copy"
        );
    }
}
