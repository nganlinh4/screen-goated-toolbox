use super::*;

#[test]
fn a_recorder_rejection_carries_its_code_and_keeps_the_message_for_logs() {
    let busy = IpcRejection::new(
        RecorderCause::RecordingActive,
        "A recording is already active",
    );
    assert_eq!(
        busy.to_json(),
        json!({ "failureKind": "recording_active", "message": "A recording is already active" })
    );
    assert_eq!(busy.message(), "A recording is already active");

    let plain = IpcRejection::from("Unknown command: get_windows");
    assert_eq!(plain.to_json(), json!("Unknown command: get_windows"));
}

#[test]
fn a_typed_rejection_survives_an_anyhow_chain() {
    let closing = IpcRejection::new(RecorderCause::RecorderClosing, "closing");
    let error = anyhow::Error::new(closing.clone()).context("start compatibility capture");
    assert_eq!(IpcRejection::from_error(&error), closing);

    let raw = anyhow::anyhow!("ffmpeg exited").context("start compatibility capture");
    assert_eq!(
        IpcRejection::from_error(&raw).to_json(),
        json!("start compatibility capture: ffmpeg exited")
    );
}

#[test]
fn an_export_failure_names_its_cause() {
    let cases = [
        (
            "write output: There is not enough space on the disk. (os error 112)",
            Some("disk_full"),
        ),
        ("Export already in progress", Some("export_running")),
        ("GPU init failed: no adapter", Some("gpu_unavailable")),
        (
            "Media Foundation encoder rejected the format",
            Some("encoder_unavailable"),
        ),
        ("Clip is missing its source file", Some("file_missing")),
        (
            "Narration audio: Gemini API HTTP 429 RESOURCE_EXHAUSTED quota",
            Some("quota_exhausted"),
        ),
        ("frame pipeline hung up", None),
    ];
    for (message, code) in cases {
        let rejection = IpcRejection::export(message.to_string());
        let reply = rejection.to_json();
        assert_eq!(
            reply.get("failureKind").and_then(Value::as_str),
            code,
            "{message}"
        );
        if code.is_none() {
            assert_eq!(reply, json!(message));
        }
    }
    let quota = IpcRejection::export("Gemini API HTTP 429 RESOURCE_EXHAUSTED".into());
    assert_eq!(quota.to_json()["provider"], json!("google"));
}

#[test]
fn a_failed_job_reports_the_kind_and_the_provider_it_used() {
    let quota = JobFailure::of_text(
        "HTTP 429 RESOURCE_EXHAUSTED: quota exceeded",
        Some("gemini"),
    );
    assert_eq!(quota.kind(), Some("quota_exhausted"));
    assert_eq!(quota.provider(), Some("google"));

    let missing = JobFailure::of_text("NO_API_KEY:groq", None);
    assert_eq!(missing.kind(), Some("missing_key"));
    assert_eq!(missing.provider(), Some("groq"));

    let disabled = JobFailure::of_text("PROVIDER_DISABLED:groq", None);
    assert_eq!(disabled.kind(), Some("provider_disabled"));
    assert_eq!(disabled.provider(), Some("groq"));
    for (raw, code) in [
        ("SEARCH_UNSUPPORTED: model has no web search", "unsupported"),
        ("EMPTY_MODEL_RESPONSE: no text", "bad_response"),
    ] {
        assert_eq!(
            JobFailure::of_text(raw, Some("google")).kind(),
            Some(code),
            "{raw}"
        );
    }

    let internal = JobFailure::of_text("segment table was empty", Some("groq"));
    assert_eq!(internal, JobFailure::default());
    assert_eq!(
        serde_json::to_value(&internal).unwrap(),
        json!({ "failureKind": null, "failureProvider": null })
    );
}
