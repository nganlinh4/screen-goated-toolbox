use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::json;

use super::*;
use crate::key::Button;
use crate::types::{ControlSummary, ModelSpec, TabSummary, WindowSummary};

#[test]
fn config_view_page_text_rejected_target_and_http_round_trip() {
    let cfg = SessionConfig {
        voice: "Aoede".into(),
        voice_enabled: true,
        mic_enabled: false,
        max_command_chars: 2_000,
        ui_language: "en".into(),
        verbose_logging: true,
        text_diagnostics_enabled: false,
        api_keys: HashMap::from([("google".into(), "k1".into())]),
        capabilities: HostCapabilities {
            platform: "android".into(),
            has_shell: true,
            shell_label: "sh".into(),
            ..HostCapabilities::default()
        },
        catalog: ModelCatalog {
            live_api_model: "gemini-live".into(),
            working: vec![ModelSpec {
                id: "w1".into(),
                api_name: "w1-api".into(),
                provider: "google".into(),
            }],
            ..ModelCatalog::default()
        },
    };
    let decoded_cfg: SessionConfig =
        serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
    assert_eq!(decoded_cfg, cfg);

    let view = View {
        screen: Screen {
            area: Area {
                left: 0,
                top: 0,
                width: 1080,
                height: 2400,
            },
            number: 1,
            count: 1,
        },
        front_id: 9,
        front_title: "App".into(),
        jpeg: vec![0xFF, 0xD8, 0xFF],
        notes: "notes".into(),
        glance: vec![1, 2, 3],
        snapshot: Snapshot {
            windows: vec![WindowSummary {
                handle: 9,
                title: "App".into(),
                ..WindowSummary::default()
            }],
            handles: vec![9],
            tabs: vec![TabSummary {
                title: "Home".into(),
                selected: true,
                owner_handle: 9,
            }],
            controls: vec![ControlSummary {
                id: 1,
                kind: "button".into(),
                name: "Go".into(),
                ..ControlSummary::default()
            }],
            url: Some("https://example.test".into()),
            cursor: Some((10, 20)),
            media: None,
            overlays: None,
        },
    };
    let wire_view = WireView::from(&view);
    let round_view = serde_json::from_str::<WireView>(&serde_json::to_string(&wire_view).unwrap())
        .unwrap()
        .into_view()
        .unwrap();
    assert_eq!(round_view, view);

    let page = PageText::from_visible_and_full("vis", "before vis after", 16, false);
    let page_json = serde_json::to_value(&page).unwrap();
    assert_eq!(decode_page_text(page_json).unwrap(), Some(page));

    let rejected = vec![RejectedTarget {
        from_url: Some("https://example.test".into()),
        resolved_name: "Item".into(),
        resolved_kind: "link".into(),
        mark: Some("id-3".into()),
        model_point: Some((120.0, 240.0)),
        reason: "detour".into(),
        ..RejectedTarget::default()
    }];
    let rej_json = serde_json::to_value(&rejected).unwrap();
    assert_eq!(decode_rejected_targets(rej_json).unwrap(), rejected);

    let http = HttpResponse {
        status: 200,
        body: "{\"ok\":true}".into(),
    };
    let wire_http = WireHttpResponse::from(&http);
    assert_eq!(
        HttpResponse::from(
            serde_json::from_str::<WireHttpResponse>(&serde_json::to_string(&wire_http).unwrap())
                .unwrap()
        ),
        http
    );
}

#[test]
fn job_report_live_poll_and_envelope_round_trip() {
    let job = Job {
        call: "c1".into(),
        tool: "project".into(),
        goal: "Open the requested item".into(),
        work: Work::Steps(Plan {
            app: Some("Browser".into()),
            steps: vec![Step {
                action: Action::Click {
                    button: Button::Left,
                    times: 1,
                },
                target: Target {
                    id: Some(3),
                    name: Some("Open".into()),
                    point: Some((100.0, 200.0)),
                },
                is_optional: false,
            }],
        }),
        rejected_targets: vec![RejectedTarget {
            resolved_name: "Wrong".into(),
            ..RejectedTarget::default()
        }],
        pre_vet_answered: true,
        changes_state: true,
        resolved_doubted: false,
    };
    let encoded_job = serialize_job(&job, 7);
    assert_eq!(encoded_job["generation"], 7);
    assert_eq!(encoded_job["goal"], "Open the requested item");
    assert_eq!(encoded_job["pre_vet_answered"], true);
    assert_eq!(encoded_job["changes_state"], true);
    assert_eq!(encoded_job["resolved_doubted"], false);
    assert_eq!(encoded_job["work"]["kind"], "steps");
    assert_eq!(encoded_job["rejected_targets"][0]["resolved_name"], "Wrong");

    let report_json = json!({
        "answer": { "status": "done" },
        "resolved_targets": [{ "name": "Open", "kind": "button", "method": "id" }],
        "from_url": "https://a.test",
        "to_url": "https://b.test",
        "new_tab": false,
        "pictures": [{ "label": "shot", "jpeg_b64": STANDARD.encode([1, 2, 3]) }]
    });
    let report = serde_json::from_value::<WireReport>(report_json)
        .unwrap()
        .into_report("c1", "project")
        .unwrap();
    assert_eq!(report.call, "c1");
    assert_eq!(report.pictures[0].jpeg, vec![1, 2, 3]);
    assert_eq!(report.resolved_targets[0].name, "Open");

    let poll_frame = WireLivePoll::Frame {
        json: r#"{"setupComplete":{}}"#.into(),
    };
    assert!(matches!(
        poll_frame.into_live_poll().unwrap(),
        LivePoll::Frame(f) if f.setup_complete
    ));
    let poll_error = WireLivePoll::Frame {
        json: r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"quota gone"}}"#
            .into(),
    };
    let err = poll_error
        .into_live_poll()
        .expect_err("server error frame must return Err");
    assert_eq!(
        err.downcast_ref::<LiveTransportError>(),
        Some(&LiveTransportError::ServerError {
            code: Some(429),
            status: Some("RESOURCE_EXHAUSTED".into()),
            message: "quota gone".into(),
        })
    );
    assert_eq!(
        WireLivePoll::Timeout.into_live_poll().unwrap(),
        LivePoll::Timeout
    );

    let ok = encode_ok(json!({ "ready": true }));
    assert_eq!(decode_envelope(&ok).unwrap(), json!({ "ready": true }));
    let err = encode_err("boom");
    assert!(
        decode_envelope(&err)
            .unwrap_err()
            .to_string()
            .contains("boom")
    );
    assert_eq!(
        decode_pcm16_le(&encode_pcm16_le(&[-32_768, 0, 1234, 32_767])),
        vec![-32_768, 0, 1234, 32_767]
    );
    assert_eq!(decode_stopped("user_spoke"), Stopped::UserSpoke);
    assert_eq!(decode_stopped("escape_pressed"), Stopped::EscapePressed);

    let look_json = serialize_work(&Work::Look(crate::types::LookRequest {
        screen: Some(2),
        name: String::new(),
        area: Some([10.0, 20.0, 300.0, 400.0]),
    }));
    assert_eq!(look_json["kind"], "look");
    assert_eq!(look_json["request"]["screen"], 2);
    assert_eq!(
        look_json["request"]["area"],
        json!([10.0, 20.0, 300.0, 400.0])
    );

    let playback_json = serialize_work(&Work::Playback(crate::types::PlaybackRequest {
        action: crate::types::PlaybackAction::Pause,
        player: Some("PlayerA".into()),
    }));
    assert_eq!(playback_json["kind"], "playback");
    assert_eq!(playback_json["action"], "pause");
    assert_eq!(playback_json["player"], "PlayerA");
}

#[test]
fn ws_socket_id_stays_synchronized_across_http_request_and_reconnect() {
    use std::sync::atomic::{AtomicU64, Ordering};

    let next_req = AtomicU64::new(1);
    let mut open_sockets = std::collections::HashMap::<u64, &str>::new();

    // 1. Open initial socket (id=1).
    let first_req = next_req.fetch_add(1, Ordering::Relaxed);
    let first_id = resolve_ws_socket_id(&json!({ "socket_id": first_req }), first_req);
    assert_eq!(first_id, 1);
    open_sockets.insert(first_id, "first");

    // 2. Interleaved HTTP request advances shared counter (id=2).
    let http_req = next_req.fetch_add(1, Ordering::Relaxed);
    assert_eq!(http_req, 2);

    // 3. Reconnect opens socket with id=3; host honors requested id.
    let second_req = next_req.fetch_add(1, Ordering::Relaxed);
    let second_id = resolve_ws_socket_id(&json!({ "socket_id": second_req }), second_req);
    assert_eq!(second_id, 3);
    open_sockets.insert(second_id, "second");
    assert_eq!(open_sockets.get(&second_id), Some(&"second"));

    // 4. If host returns an explicit socket_id, Rust honors it; if absent, falls back to requested.
    assert_eq!(resolve_ws_socket_id(&json!({ "socket_id": 42 }), 4), 42);
    assert_eq!(resolve_ws_socket_id(&json!({}), 5), 5);
}
