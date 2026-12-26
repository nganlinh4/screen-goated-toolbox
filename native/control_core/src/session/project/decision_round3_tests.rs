use std::sync::Arc;
use std::time::Duration;

use anyhow::anyhow;
use serde_json::{Value, json};

use super::*;
use crate::host::{Cancel, HostLiveSocket, HostRuntime, HostStage, HostTransport, HttpResponse};
use crate::types::{HostCapabilities, ModelCatalog, Work};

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

fn resolved_for(platform: &str, answer: Value, completed: &[u128]) -> Next {
    let transport: Arc<dyn HostTransport> = Arc::new(NoNet);
    let runtime: Arc<dyn HostRuntime> = Arc::new(PlatformRuntime {
        caps: HostCapabilities {
            platform: platform.to_string(),
            ..HostCapabilities::default()
        },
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

fn clipboard_call(state: &str, text: Option<&str>) -> Value {
    let mut system = json!({
        "request": "clipboard_set",
        "action_id": "clipboard_set",
    });
    if let Some(value) = text {
        system["text"] = json!(value);
    }
    json!({
        "seen": "",
        "state": state,
        "say": "Updated clipboard.",
        "tool": "system",
        "system": system,
    })
}

fn fingerprint_of(answer: Value) -> (String, u128) {
    let Next::Act {
        tool,
        work,
        summary,
        ..
    } = resolved_for("windows", answer, &[])
    else {
        panic!("expected Act to compute fingerprint");
    };
    (summary, fingerprint::of_work(tool, &work))
}

#[test]
fn round3_f9_terminal_invalid_system_request_returns_error_not_finished() {
    for bad in [
        clipboard_call("done", None),
        json!({ "seen": "", "state": "done", "say": "Done.", "tool": "system", "system": {} }),
        json!({ "seen": "", "state": "done", "say": "Done.", "tool": "do", "steps": [] }),
        json!({ "seen": "", "state": "done", "say": "Done.", "tool": "dance" }),
    ] {
        let out = resolved_for("windows", bad, &[]);
        assert!(
            matches!(out, Next::Unusable(_)),
            "expected Unusable parse error for terminal invalid operation"
        );
    }
}

#[test]
fn round3_f9_terminal_system_request_after_failed_attempt_executes_instead_of_finished() {
    let answer = clipboard_call("done", Some("alpha"));
    let (summary, fp) = fingerprint_of(answer.clone());
    let mut rec = record::Record::default();
    let failed_entry = record::entry(
        &summary,
        &json!({ "status": "problem", "problem": "clipboard unavailable" }),
    );
    rec.add_with_outcome(
        "",
        failed_entry,
        None,
        true,
        record::RecordedOutcome {
            fingerprint: Some(fp),
            scope: fingerprint::MutationScope::Clipboard,
            completed: false,
        },
    );
    let out = resolved_for("windows", answer, &rec.completed_fingerprints());
    assert!(
        matches!(out, Next::Act { tool: "system", .. }),
        "expected Act after failed prior clipboard_set, did not execute"
    );
}

#[test]
fn round3_f9_terminal_system_request_with_changed_arguments_executes_instead_of_finished() {
    let (prev_summary, prev_fp) = fingerprint_of(clipboard_call("done", Some("alpha")));
    let mut rec = record::Record::default();
    let ok_entry = record::entry(&prev_summary, &json!({ "status": "done" }));
    rec.add_with_outcome(
        "",
        ok_entry,
        None,
        false,
        record::RecordedOutcome {
            fingerprint: Some(prev_fp),
            scope: fingerprint::MutationScope::Clipboard,
            completed: true,
        },
    );
    let next_answer = clipboard_call("done", Some("beta"));
    let out = resolved_for("windows", next_answer, &rec.completed_fingerprints());
    assert!(
        matches!(
            out,
            Next::Act {
                tool: "system",
                work: Work::System(ref req),
                ..
            } if req.args["text"] == "beta"
        ),
        "expected Act with text='beta' after prior clipboard_set with different args"
    );
}

#[test]
fn round3_f9_terminal_exact_same_succeeded_request_returns_finished_without_logging_private_text() {
    let answer = clipboard_call("done", Some("secret-value-123"));
    let (summary, fp) = fingerprint_of(answer.clone());
    assert!(
        !summary.contains("secret-value-123"),
        "summary leaked private argument: {summary}"
    );
    let mut rec = record::Record::default();
    let ok_entry = record::entry(&summary, &json!({ "status": "done" }));
    rec.add_with_outcome(
        "",
        ok_entry,
        None,
        false,
        record::RecordedOutcome {
            fingerprint: Some(fp),
            scope: fingerprint::MutationScope::Clipboard,
            completed: true,
        },
    );
    let full = rec.in_full();
    assert!(
        !full.contains("secret-value-123"),
        "record history leaked private argument: {full}"
    );
    let out = resolved_for("windows", answer, &rec.completed_fingerprints());
    assert!(matches!(out, Next::Finished(ref s) if s == "Updated clipboard."));

    // Same fields parsed in a different JSON key order still match.
    let reordered: Value = serde_json::from_str(
        r#"{"state":"done","say":"Updated clipboard.","tool":"system","system":{"text":"secret-value-123","action_id":"clipboard_set","request":"clipboard_set"}}"#,
    )
    .unwrap();
    let out_reordered = resolved_for("windows", reordered, &rec.completed_fingerprints());
    assert!(matches!(out_reordered, Next::Finished(ref s) if s == "Updated clipboard."));

    // Detouring clears completion eligibility.
    rec.mark_last_detoured();
    assert!(rec.completed_fingerprints().is_empty());
}

#[test]
fn round3_f9_bare_completion_still_finishes() {
    let omitted = json!({ "seen": "all done", "state": "done", "say": "Complete." });
    assert!(matches!(
        resolved_for("windows", omitted, &[]),
        Next::Finished(s) if s == "Complete."
    ));
    let none_tool = json!({ "seen": "all done", "state": "done", "say": "Done.", "tool": "none" });
    assert!(matches!(
        resolved_for("windows", none_tool, &[]),
        Next::Finished(s) if s == "Done."
    ));
}

#[test]
fn round3_f11_windows_volume_set_with_inline_percentage_in_request_is_accepted() {
    let answer = json!({
        "seen": "",
        "state": "act",
        "tool": "system",
        "system": {
            "request": "set volume to 40%",
            "action_id": "volume_set",
            "value": Value::Null,
        }
    });
    let out = resolved_for("windows", answer, &[]);
    assert!(
        matches!(
            out,
            Next::Act {
                tool: "system",
                work: Work::System(ref req),
                ..
            } if req.action == "volume_set" && req.args["request"] == "set volume to 40%"
        ),
        "expected Windows volume_set with inline percentage in request to be accepted"
    );

    // Windows still rejects missing inline percent, out-of-range percent, and string value.
    for bad in [
        json!({ "request": "lower volume", "action_id": "volume_set", "value": Value::Null }),
        json!({ "request": "set volume to 150%", "action_id": "volume_set", "value": Value::Null }),
        json!({ "request": "set volume to 40%", "action_id": "volume_set", "value": "40" }),
    ] {
        assert!(
            parsers::parse_system_for_platform(&bad, "windows").is_err(),
            "expected Windows to reject {bad}"
        );
    }
}

#[test]
fn round3_f11_explicit_numeric_volume_set_is_accepted_on_windows_and_android() {
    let answer = json!({
        "seen": "",
        "state": "act",
        "tool": "system",
        "system": {
            "request": "set volume",
            "action_id": "volume_set",
            "value": 40,
        }
    });
    for platform in ["windows", "android"] {
        let out = resolved_for(platform, answer.clone(), &[]);
        assert!(
            matches!(
                out,
                Next::Act {
                    tool: "system",
                    work: Work::System(ref req),
                    ..
                } if req.action == "volume_set" && req.args["value"] == 40
            ),
            "expected explicit numeric volume_set to be accepted on {platform}"
        );
    }
}

#[test]
fn round3_f11_android_volume_set_rejects_missing_or_non_integer_value_even_with_request_percent() {
    for bad_value in [Value::Null, json!("40")] {
        let answer = json!({
            "seen": "",
            "state": "act",
            "tool": "system",
            "system": {
                "request": "set volume to 40%",
                "action_id": "volume_set",
                "value": bad_value,
            }
        });
        let out = resolved_for("android", answer, &[]);
        assert!(
            matches!(out, Next::Unusable(ref p) if p.starts_with("system:")),
            "expected android volume_set to reject non-integer/null value"
        );
    }
}
