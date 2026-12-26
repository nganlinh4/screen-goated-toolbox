use std::sync::Arc;

use serde_json::{Value, json};

use super::stubs::{sample_view, stub_host};
use super::{Next, decision, rehearse};
use crate::host::{Cancel, HostRuntime, HostStage};
use crate::steps::{Action, Plan, Step, Target};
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

fn clipboard_terminal(text: &str) -> Value {
    json!({
        "seen": "",
        "state": "done",
        "say": "Updated clipboard.",
        "tool": "system",
        "system": {
            "request": "clipboard_set",
            "action_id": "clipboard_set",
            "text": text,
        }
    })
}

fn done() -> Value {
    json!({ "status": "done" })
}

#[test]
fn round4_f7_overwritten_clipboard_write_executes_again_on_windows_and_android() {
    let mut job = rehearse(vec![clipboard_act("alpha"), clipboard_act("beta")]);
    job.act();
    job.report(done(), None);
    job.act();
    job.report(done(), None);
    job.told();
    let completed = job.round(2).completed_fingerprints.clone();

    for platform in ["windows", "android"] {
        let repeat_a = resolve_for(platform, clipboard_terminal("alpha"), &completed);
        assert!(
            matches!(
                repeat_a,
                Next::Act {
                    tool: "system",
                    work: Work::System(ref req),
                    ..
                } if req.args["text"] == "alpha"
            ),
            "{platform}: overwritten clipboard write A must re-execute, got Finished"
        );
        let repeat_b = resolve_for(platform, clipboard_terminal("beta"), &completed);
        assert!(
            matches!(repeat_b, Next::Finished(ref s) if s == "Updated clipboard."),
            "{platform}: latest clipboard write B should remain suppressed"
        );
    }

    // Uncertain/failed later write B also invalidates A's currency guarantee.
    let mut uncertain = rehearse(vec![clipboard_act("alpha"), clipboard_act("beta")]);
    uncertain.act();
    uncertain.report(done(), None);
    uncertain.act();
    uncertain.report(json!({ "status": "problem", "problem": "timeout" }), None);
    uncertain.told();
    let completed_uncertain = uncertain.round(2).completed_fingerprints.clone();
    for platform in ["windows", "android"] {
        assert!(
            matches!(
                resolve_for(platform, clipboard_terminal("alpha"), &completed_uncertain),
                Next::Act { tool: "system", .. }
            ),
            "{platform}: uncertain later clipboard write B must invalidate A"
        );
        assert!(
            matches!(
                resolve_for(platform, clipboard_terminal("beta"), &completed_uncertain),
                Next::Act { tool: "system", .. }
            ),
            "{platform}: failed clipboard write B must not be marked finished"
        );
    }
}

#[test]
fn round4_f7_broad_action_invalidates_prior_scoped_mutation() {
    let ui_step = Ok(Next::Act {
        job: "Click".to_string(),
        tool: "do",
        work: Work::Steps(Plan {
            app: None,
            steps: vec![Step {
                action: Action::Press {
                    keys: "ctrl+c".to_string(),
                    chords: Vec::new(),
                },
                target: Target::default(),
                is_optional: false,
            }],
        }),
        summary: "press ctrl+c".to_string(),
        verify_after: true,
    });
    let mut job = rehearse(vec![clipboard_act("alpha"), ui_step]);
    job.act();
    job.report(done(), None);
    job.act();
    job.report(done(), Some(sample_view(200)));
    job.told();
    let completed = job.round(2).completed_fingerprints.clone();

    for platform in ["windows", "android"] {
        let out = resolve_for(platform, clipboard_terminal("alpha"), &completed);
        assert!(
            matches!(out, Next::Act { tool: "system", .. }),
            "{platform}: broad UI step must invalidate earlier clipboard write A"
        );
    }
}

#[test]
fn round4_f7_immediate_repeat_and_readonly_interleaving_still_suppress_with_key_order_invariance() {
    let secret = "private-clip-999";
    let look_act = Ok(Next::Act {
        job: "Look".to_string(),
        tool: "look",
        work: Work::Look(LookRequest::default()),
        summary: "look {}".to_string(),
        verify_after: true,
    });
    let mut job = rehearse(vec![clipboard_act(secret), look_act]);
    job.act();
    job.report(done(), None);
    job.act();
    let after_write = job.round(1).completed_fingerprints.clone();
    assert!(!job.round(1).record.contains(secret));
    let reordered: Value = serde_json::from_str(
        r#"{"state":"done","say":"Updated clipboard.","tool":"system","system":{"text":"private-clip-999","action_id":"clipboard_set","request":"clipboard_set"}}"#,
    )
    .unwrap();
    assert!(matches!(
        resolve_for("windows", reordered.clone(), &after_write),
        Next::Finished(ref s) if s == "Updated clipboard."
    ));

    job.report(done(), Some(sample_view(120)));
    job.told();
    let after_look = job.round(2).completed_fingerprints.clone();
    assert!(!job.round(2).record.contains(secret));
    for platform in ["windows", "android"] {
        assert!(matches!(
            resolve_for(platform, reordered.clone(), &after_look),
            Next::Finished(ref s) if s == "Updated clipboard."
        ));
    }
}

#[test]
fn round4_f7_mutation_scope_invalidates_only_overlapping_domains() {
    use super::super::fingerprint::{self, MutationScope};
    use crate::types::{PlaybackAction, PlaybackRequest};

    let vol_sys = Work::System(SystemRequest {
        action: "volume_set".into(),
        args: json!({ "request": "volume_set", "action_id": "volume_set", "value": 40 }),
    });
    let vol_play = Work::Playback(PlaybackRequest {
        action: PlaybackAction::SetVolume(25),
        player: None,
    });
    let vol_read = Work::System(SystemRequest {
        action: "volume_status".into(),
        args: json!({ "request": "volume_status", "action_id": "volume_status" }),
    });
    let edit_a = Work::System(SystemRequest {
        action: "exact_edit".into(),
        args: json!({ "path": "C:\\tmp\\Alpha.txt" }),
    });
    let save_a = Work::System(SystemRequest {
        action: "save_artifact".into(),
        args: json!({ "path": "c:/tmp/alpha.txt" }),
    });
    let edit_b = Work::System(SystemRequest {
        action: "exact_edit".into(),
        args: json!({ "path": "C:\\tmp\\Beta.txt" }),
    });
    let clip = Work::System(SystemRequest {
        action: "clipboard_set".into(),
        args: json!({ "request": "clipboard_set", "text": "x" }),
    });
    let unknown = Work::System(SystemRequest {
        action: "future_custom_action".into(),
        args: json!({ "request": "future_custom_action" }),
    });

    assert_eq!(fingerprint::scope_of_work(&vol_sys), MutationScope::Volume);
    assert_eq!(fingerprint::scope_of_work(&vol_play), MutationScope::Volume);
    assert_eq!(
        fingerprint::scope_of_work(&vol_read),
        MutationScope::ReadOnly
    );
    assert!(
        fingerprint::scope_of_work(&vol_sys).invalidated_by(fingerprint::scope_of_work(&vol_play))
    );
    assert!(
        fingerprint::scope_of_work(&vol_read).invalidated_by(fingerprint::scope_of_work(&vol_sys))
    );
    assert!(
        fingerprint::scope_of_work(&edit_a).invalidated_by(fingerprint::scope_of_work(&save_a))
    );
    assert!(
        !fingerprint::scope_of_work(&edit_a).invalidated_by(fingerprint::scope_of_work(&edit_b))
    );
    assert!(
        !fingerprint::scope_of_work(&clip).invalidated_by(fingerprint::scope_of_work(&vol_sys))
    );
    assert_eq!(fingerprint::scope_of_work(&unknown), MutationScope::Broad);
    assert!(fingerprint::scope_of_work(&clip).invalidated_by(fingerprint::scope_of_work(&unknown)));
}
