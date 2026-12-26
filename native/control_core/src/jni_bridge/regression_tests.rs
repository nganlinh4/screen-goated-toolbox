//! Deterministic regression tests for dispatch-generation retirement,
//! structured system-request validation/serialization, and target-vet wire envelopes.

#[cfg(feature = "jni")]
use std::collections::VecDeque;
#[cfg(feature = "jni")]
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
#[cfg(feature = "jni")]
use std::sync::{Arc, Barrier, Mutex};
#[cfg(feature = "jni")]
use std::thread;

use serde_json::{Value, json};

use super::batch_protocol::{
    WireBatchPassCheckRequest, WireBatchPassCheckVerdict, encode_batch_pass_result,
};
use super::protocol::{decode_envelope, encode_err_coded, serialize_work};
#[cfg(feature = "jni")]
use super::protocol::{ops, serialize_job};
use super::vet_protocol::{WireVetResolvedTargetVerdict, encode_vet_result};
use crate::hands_shared::{PassCheckOutcome, PassObservation, ask_pass};
use crate::host::{Cancel, HostLiveSocket, HostTransport, HttpResponse};
use crate::judge::Judge;
use crate::session::project::vet::ResolvedTargetVerdict;
use crate::session::project::{core_schema, parse_system};
#[cfg(feature = "jni")]
use crate::types::Job;
use crate::types::{Stopped, Trouble, Work};

#[cfg(feature = "jni")]
fn sample_job(call: &str) -> Job {
    Job {
        call: call.into(),
        tool: "system".into(),
        goal: "Run a test action".into(),
        work: Work::System(
            parse_system(&json!({ "request": "datetime" })).expect("valid system request"),
        ),
        rejected_targets: Vec::new(),
        pre_vet_answered: false,
        changes_state: true,
        resolved_doubted: false,
    }
}

#[cfg(feature = "jni")]
#[test]
fn retired_generation_after_precheck_has_zero_effects_and_fresh_job_runs() {
    let generation = Arc::new(AtomicU64::new(1));
    let busy_gen = Arc::new(AtomicU64::new(0));
    let reports = Arc::new(Mutex::new(VecDeque::new()));
    let retired_gen = Arc::new(AtomicU64::new(0));
    let provider_effects = Arc::new(AtomicUsize::new(0));

    let precheck_passed = Arc::new(Barrier::new(2));
    let retire_finished = Arc::new(Barrier::new(2));

    let job_a = sample_job("job-a");
    let job_a_gen = generation.load(Ordering::SeqCst);
    busy_gen.store(job_a_gen, Ordering::SeqCst);

    let worker_gen = Arc::clone(&generation);
    let worker_busy = Arc::clone(&busy_gen);
    let worker_reports = Arc::clone(&reports);
    let worker_retired = Arc::clone(&retired_gen);
    let worker_effects = Arc::clone(&provider_effects);
    let worker_precheck = Arc::clone(&precheck_passed);
    let worker_retire_done = Arc::clone(&retire_finished);

    let worker = thread::spawn(move || {
        let should_run = super::host_ui::worker_should_run(job_a_gen, &worker_gen);
        assert!(should_run, "pre-check must succeed before retire runs");
        worker_precheck.wait();
        worker_retire_done.wait();

        let payload = serialize_job(&job_a, job_a_gen);
        assert_eq!(payload["generation"], 1);
        let report = super::host_ui::execute_wire_job(&job_a, &payload, |wire| {
            let wire_gen = wire["generation"].as_u64().expect("generation field");
            if wire_gen <= worker_retired.load(Ordering::SeqCst) {
                return Ok(json!({
                    "call": wire["call"],
                    "tool": wire["tool"],
                    "answer": {
                        "finished_steps": 0,
                        "of": 1,
                        "status": "stopped",
                        "because": "the user started speaking",
                        "next": "Do not continue on your own."
                    }
                }));
            }
            worker_effects.fetch_add(1, Ordering::SeqCst);
            Ok(json!({
                "call": wire["call"],
                "tool": wire["tool"],
                "answer": { "finished_steps": 1, "of": 1, "status": "done" }
            }))
        });
        super::host_ui::worker_finish_job(
            job_a_gen,
            &worker_gen,
            &worker_busy,
            &worker_reports,
            report,
        )
    });

    precheck_passed.wait();
    let new_gen = super::host_ui::retire_generation(&generation, &busy_gen, &reports);
    let retire_payload = super::host_ui::retired_payload(Stopped::UserSpoke, new_gen);
    assert_eq!(retire_payload["reason"], "user_spoke");
    assert_eq!(retire_payload["generation"], 1);
    let invalid_gen = retire_payload["generation"]
        .as_u64()
        .expect("retire generation");
    retired_gen.fetch_max(invalid_gen, Ordering::SeqCst);
    retire_finished.wait();

    let pushed_a = worker.join().expect("worker finished");
    assert!(!pushed_a, "retired job report must be discarded");
    assert_eq!(provider_effects.load(Ordering::SeqCst), 0);
    assert!(reports.lock().expect("reports lock").is_empty());

    let job_b = sample_job("job-b");
    let job_b_gen = generation.load(Ordering::SeqCst);
    assert_eq!(job_b_gen, 2);
    busy_gen.store(job_b_gen, Ordering::SeqCst);
    assert!(super::host_ui::worker_should_run(job_b_gen, &generation));
    let payload_b = serialize_job(&job_b, job_b_gen);
    assert_eq!(payload_b["generation"], 2);
    let report_b = super::host_ui::execute_wire_job(&job_b, &payload_b, |wire| {
        let wire_gen = wire["generation"].as_u64().expect("generation field");
        assert!(wire_gen > retired_gen.load(Ordering::SeqCst));
        provider_effects.fetch_add(1, Ordering::SeqCst);
        Ok(json!({
            "call": wire["call"],
            "tool": wire["tool"],
            "answer": { "finished_steps": 1, "of": 1, "status": "done" }
        }))
    });
    assert!(super::host_ui::worker_finish_job(
        job_b_gen,
        &generation,
        &busy_gen,
        &reports,
        report_b,
    ));
    assert_eq!(provider_effects.load(Ordering::SeqCst), 1);
    assert_eq!(reports.lock().expect("reports lock").len(), 1);
}

#[test]
fn system_schema_parser_and_wire_serialization_cover_structured_requests() {
    let schema = core_schema();
    let props = schema["properties"]["system"]["properties"]
        .as_object()
        .expect("system schema properties");

    let valid_cases = vec![
        json!({ "request": "clipboard_set", "text": "value" }),
        json!({ "request": "clipboard_set", "text": "" }),
        json!({ "request": "volume_set", "value": 40 }),
        json!({ "request": "list_files", "path": "/tmp", "kind": "file", "extensions": ["txt"], "sort_by": "name", "descending": false, "limit": 20 }),
        json!({
            "request": "exact_edit",
            "path": "/tmp/a.txt",
            "expected_sha256": "abc123",
            "replacements": [{ "old_text": "before", "new_text": "", "expected_count": 1 }]
        }),
        json!({ "request": "save_artifact", "artifact_id": "art-1", "path": "/tmp/out.txt", "overwrite": true }),
        json!({ "request": "read_artifact", "artifact_id": "art-1" }),
        json!({ "request": "browser_history", "direction": "back" }),
        json!({ "request": "browser_eval", "code": "document.title" }),
        json!({ "request": "browser_dialog", "accept": false, "prompt_text": "" }),
        json!({ "request": "browser_upload", "selector": "input[type=file]", "path": "/tmp/in.bin" }),
        json!({ "request": "browser_wait_for", "selector": "#ready", "timeout_ms": 2500 }),
        json!({ "request": "launch_app", "package": "com.example.app" }),
        json!({ "request": "settings", "section": "display" }),
    ];

    for case in valid_cases {
        for key in case.as_object().expect("object").keys() {
            assert!(
                props.contains_key(key),
                "core_schema system.properties missing field {key}"
            );
        }
        let parsed = parse_system(&case).unwrap_or_else(|e| panic!("rejected {case}: {e}"));
        let wire = serialize_work(&Work::System(parsed));
        assert_eq!(wire["kind"], "system");
        assert_eq!(wire["request"]["action"], case["request"]);
        assert_eq!(wire["request"]["args"], case);
    }

    let invalid_cases = vec![
        json!({ "request": "clipboard_set" }),
        json!({ "request": "clipboard_set", "text": Value::Null }),
        json!({ "request": "clipboard_set", "text": 123 }),
        json!({ "request": "volume_set" }),
        json!({ "request": "volume_set", "value": "50" }),
        json!({ "request": "list_files" }),
        json!({ "request": "exact_edit", "path": "/tmp/a.txt", "expected_sha256": "abc123", "replacements": [] }),
        json!({ "request": "exact_edit", "path": "/tmp/a.txt", "expected_sha256": "abc123", "replacements": [{ "old_text": "a" }] }),
        json!({ "request": "save_artifact", "artifact_id": "art-1" }),
        json!({ "request": "read_artifact" }),
        json!({ "request": "browser_history" }),
        json!({ "request": "browser_history", "direction": "sideways" }),
        json!({ "request": "browser_eval", "code": "   " }),
        json!({ "request": "browser_dialog" }),
        json!({ "request": "browser_dialog", "accept": "true" }),
        json!({ "request": "browser_upload", "selector": "#f" }),
        json!({ "request": "browser_wait_for" }),
        json!({ "request": "launch_app" }),
        json!({ "request": "settings" }),
    ];
    for case in invalid_cases {
        assert!(
            parse_system(&case).is_err(),
            "expected parse_system to reject {case}"
        );
    }
}

#[test]
fn vet_wire_envelopes_distinguish_allowed_denied_stopped_and_coded_errors() {
    let allowed_bytes = encode_vet_result(Ok(ResolvedTargetVerdict {
        allowed: true,
        rejected_locally: false,
        reason: None,
    }));
    let allowed: Value = decode_envelope(&allowed_bytes).expect("allowed envelope");
    assert_eq!(allowed, json!({ "kind": "allowed" }));
    assert_eq!(
        serde_json::from_value::<WireVetResolvedTargetVerdict>(allowed).unwrap(),
        WireVetResolvedTargetVerdict::Allowed
    );

    let denied_bytes = encode_vet_result(Ok(ResolvedTargetVerdict {
        allowed: false,
        rejected_locally: false,
        reason: Some("mismatch".into()),
    }));
    let denied: Value = decode_envelope(&denied_bytes).expect("denied envelope");
    assert_eq!(
        denied,
        json!({ "kind": "denied", "reason": "mismatch", "doubted": true })
    );

    let local_denied_bytes = encode_vet_result(Ok(ResolvedTargetVerdict {
        allowed: false,
        rejected_locally: true,
        reason: Some("already rejected".into()),
    }));
    let local_denied: Value = decode_envelope(&local_denied_bytes).expect("local denied envelope");
    assert_eq!(
        local_denied,
        json!({ "kind": "denied", "reason": "already rejected", "doubted": false })
    );

    let stopped_bytes = encode_vet_result(Err(Trouble::Stopped(Stopped::Withdrawn)));
    let stopped: Value = decode_envelope(&stopped_bytes).expect("stopped envelope");
    assert_eq!(stopped["kind"], "stopped");
    assert!(stopped["reason"].is_string());

    let unavailable_bytes = encode_vet_result(Err(Trouble::Problem("err", "bridge down".into())));
    let unavailable: Value = serde_json::from_slice(&unavailable_bytes).unwrap();
    assert_eq!(
        unavailable,
        json!({ "ok": false, "result": Value::Null, "code": "unavailable", "error": "bridge down" })
    );

    let missing_bytes = encode_err_coded("session_missing", "session not running");
    let missing: Value = serde_json::from_slice(&missing_bytes).unwrap();
    assert_eq!(
        missing,
        json!({ "ok": false, "result": Value::Null, "code": "session_missing", "error": "session not running" })
    );

    let invalid_bytes = encode_err_coded("invalid_request", "bad json");
    let invalid: Value = serde_json::from_slice(&invalid_bytes).unwrap();
    assert_eq!(
        invalid,
        json!({ "ok": false, "result": Value::Null, "code": "invalid_request", "error": "bad json" })
    );
}

struct ScriptedDecisionTransport(std::result::Result<HttpResponse, String>);

impl HostTransport for ScriptedDecisionTransport {
    fn http_post_json(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &str,
        _: std::time::Duration,
        _: &Cancel,
    ) -> anyhow::Result<HttpResponse> {
        match &self.0 {
            Ok(resp) => Ok(resp.clone()),
            Err(err) => Err(anyhow::anyhow!("{err}")),
        }
    }

    fn gemini_generate_stream(
        &self,
        _: &str,
        _: &str,
        _: &Value,
        _: std::time::Duration,
        _: &Cancel,
        _: &mut dyn FnMut(&str),
    ) -> anyhow::Result<String> {
        Err(anyhow::anyhow!("unused"))
    }

    fn open_live_socket(
        &self,
        _: &str,
        _: &str,
        _: &Cancel,
    ) -> anyhow::Result<Box<dyn HostLiveSocket>> {
        Err(anyhow::anyhow!("unused"))
    }
}

#[test]
fn batch_pass_protocol_and_ask_pass_round_trip_all_verdicts() {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    let ok_val = decode_envelope(&encode_batch_pass_result(PassCheckOutcome::Ok)).unwrap();
    assert_eq!(ok_val, json!({ "kind": "ok" }));
    assert_eq!(
        serde_json::from_value::<WireBatchPassCheckVerdict>(ok_val).unwrap(),
        WireBatchPassCheckVerdict::Ok
    );

    let problem_val = decode_envelope(&encode_batch_pass_result(PassCheckOutcome::Problem(
        "error banner visible".into(),
    )))
    .unwrap();
    assert_eq!(
        problem_val,
        json!({ "kind": "problem", "reason": "error banner visible" })
    );

    let stopped_val = decode_envelope(&encode_batch_pass_result(PassCheckOutcome::Stopped(
        Stopped::Withdrawn,
    )))
    .unwrap();
    assert_eq!(stopped_val["kind"], "stopped");
    assert!(stopped_val["reason"].is_string());

    let unchecked_val = decode_envelope(&encode_batch_pass_result(PassCheckOutcome::Unchecked(
        "judge timeout".into(),
    )))
    .unwrap();
    assert_eq!(
        unchecked_val,
        json!({ "kind": "unchecked", "reason": "judge timeout" })
    );

    let coded_err: Value =
        serde_json::from_slice(&encode_err_coded("session_missing", "not running")).unwrap();
    assert_eq!(coded_err["ok"], false);
    assert_eq!(coded_err["code"], "session_missing");

    // Request parsing checks malformed base64 and preserves structural metadata.
    let bad_b64: WireBatchPassCheckRequest = serde_json::from_value(json!({
        "pass_index": 1,
        "after_jpeg_b64": "!!!not-base64!!!"
    }))
    .unwrap();
    assert!(bad_b64.into_pass_parts().is_err());

    let req: WireBatchPassCheckRequest = serde_json::from_value(json!({
        "goal": "Process rows",
        "after_each": "item state updated",
        "pass_label": "Row 1",
        "pass_index": 1,
        "after_jpeg_b64": STANDARD.encode([0xFFu8, 0xD8, 0xFF]),
        "before_notes": "state=open",
        "after_notes": "state=closed",
        "changed": true
    }))
    .unwrap();
    let (pic, ran, expected, number, label) = req.into_pass_parts().expect("valid pass request");
    assert_eq!(pic, vec![0xFFu8, 0xD8, 0xFF]);
    assert_eq!(number, 1);
    assert_eq!(label, "Row 1");
    assert_eq!(expected, "item state updated");
    assert!(ran.contains("Screen changed: true"));
    assert!(ran.contains("Before: state=open"));
    assert!(ran.contains("After: state=closed"));

    // Drive shared `ask_pass` through Ok, Problem, Unchecked (transport error & missing image), and Stopped.
    let pass = PassObservation {
        number,
        label: &label,
        ran: &ran,
        expected: &expected,
    };
    let ok_judge = Judge::new(
        "k".into(),
        std::sync::Arc::new(ScriptedDecisionTransport(Ok(HttpResponse {
            status: 200,
            body: json!({ "answers": { "n000": { "noul": 0.12 } } }).to_string(),
        }))),
    );
    assert_eq!(
        ask_pass(&ok_judge, &pic, pass, || Ok(())),
        PassCheckOutcome::Ok
    );

    let bad_judge = Judge::new(
        "k".into(),
        std::sync::Arc::new(ScriptedDecisionTransport(Ok(HttpResponse {
            status: 200,
            body: json!({ "answers": { "n000": { "noul": 0.94 } } }).to_string(),
        }))),
    );
    assert!(matches!(
        ask_pass(&bad_judge, &pic, pass, || Ok(())),
        PassCheckOutcome::Problem(_)
    ));

    let err_judge = Judge::new(
        "k".into(),
        std::sync::Arc::new(ScriptedDecisionTransport(Err("network down".into()))),
    );
    assert!(matches!(
        ask_pass(&err_judge, &pic, pass, || Ok(())),
        PassCheckOutcome::Unchecked(_)
    ));
    assert!(matches!(
        ask_pass(&ok_judge, &[], pass, || Ok(())),
        PassCheckOutcome::Unchecked(_)
    ));
    assert_eq!(
        ask_pass(&ok_judge, &pic, pass, || Err(Trouble::Stopped(
            Stopped::PressedStop
        ))),
        PassCheckOutcome::Stopped(Stopped::PressedStop)
    );
}

#[cfg(feature = "jni")]
#[test]
fn task_finished_event_schema_carries_optional_goal_id() {
    assert_eq!(ops::RUNTIME_TASK_FINISHED, "runtime.task_finished");
    let with_id = super::host_ui::task_finished_payload(Some(7), "done", "completed");
    assert_eq!(
        with_id,
        json!({ "goal_id": 7, "status": "done", "summary": "completed" })
    );
    let without_id = super::host_ui::task_finished_payload(None, "done", "voice turn");
    assert_eq!(
        without_id,
        json!({ "goal_id": Value::Null, "status": "done", "summary": "voice turn" })
    );
}
