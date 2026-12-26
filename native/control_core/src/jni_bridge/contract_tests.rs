//! Cross-language contract tests covering JNI wire reports, resolved-target
//! vetting codecs, and retired-generation late-report suppression.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::protocol::WireReport;
use super::vet_protocol::{WireVetResolvedTargetRequest, WireVetResolvedTargetVerdict};
use crate::host::{
    Cancel, Host, HostEyes, HostHands, HostLiveSocket, HostOrbAudio, HostRuntime, HostStage,
    HostTransport, HttpResponse,
};
use crate::judge::Judge;
use crate::session::project::vet::ResolvedTargetVerdict;
use crate::session::project::{Move, Project, Task};
use crate::types::{
    Area, Control, HostCapabilities, Job, ModelCatalog, ModelSpec, PageText, Report,
    ResolvedTargetInfo, Screen, Snapshot, Stopped, View, WindowSummary,
};

struct DummyTransport;
impl HostTransport for DummyTransport {
    fn http_post_json(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &str,
        _: Duration,
        _: &Cancel,
    ) -> Result<HttpResponse> {
        Ok(HttpResponse {
            status: 200,
            body: json!({
                "answers": {
                    "n000": { "noul": 0.01 },
                    "n001": { "noul": 0.01 },
                    "n002": { "noul": 0.01 }
                }
            })
            .to_string(),
        })
    }
    fn gemini_generate_stream(
        &self,
        _: &str,
        _: &str,
        _: &Value,
        _: Duration,
        _: &Cancel,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<String> {
        let reply = json!({
            "seen": "media playing",
            "state": "act",
            "job": "Pause media",
            "verify_after": false,
            "tool": "playback",
            "playback": { "action": "pause" }
        })
        .to_string();
        on_chunk(&reply);
        Ok(reply)
    }
    fn open_live_socket(&self, _: &str, _: &str, _: &Cancel) -> Result<Box<dyn HostLiveSocket>> {
        Err(anyhow!("unused"))
    }
}

struct DummyEyes;
impl HostEyes for DummyEyes {
    fn active_screen(&self) -> Result<Screen> {
        Ok(Screen {
            area: Area {
                left: 0,
                top: 0,
                width: 1080,
                height: 2400,
            },
            number: 1,
            count: 1,
        })
    }
    fn look(&self, screen: Screen, _: Option<(i32, i32)>) -> Result<View> {
        Ok(View {
            screen,
            front_id: 1,
            front_title: "Sample".into(),
            jpeg: vec![0xFF, 0xD8, 0xFF],
            notes: "Front: Sample".into(),
            glance: vec![0; (Screen::GLANCE.0 * Screen::GLANCE.1) as usize],
            snapshot: Snapshot::default(),
        })
    }
    fn glance(&self, _: Screen) -> Result<Vec<u8>> {
        Err(anyhow!("unused"))
    }
    fn picture(&self, _: Screen, _: Option<(i32, i32)>) -> Result<Vec<u8>> {
        Err(anyhow!("unused"))
    }
    fn close_up(&self, _: Screen, _: (i32, i32)) -> Result<(Area, Vec<u8>)> {
        Err(anyhow!("unused"))
    }
    fn crop_picture(&self, _: Screen, _: [f64; 4]) -> Result<Vec<u8>> {
        Err(anyhow!("unused"))
    }
    fn page_text(&self, _: &Cancel) -> Option<PageText> {
        None
    }
    fn front_window(&self) -> Option<WindowSummary> {
        None
    }
    fn open_windows(&self) -> Vec<WindowSummary> {
        Vec::new()
    }
    fn controls(&self, _: Screen) -> Vec<Control> {
        Vec::new()
    }
    fn front_url(&self) -> Option<String> {
        None
    }
    fn cursor_pos(&self) -> Option<(i32, i32)> {
        None
    }
    fn media_summary(&self) -> Option<String> {
        None
    }
}

struct DummyHands;
impl HostHands for DummyHands {
    fn submit(&self, _: Job) {}
    fn next_report(&self) -> Option<Report> {
        None
    }
    fn is_busy(&self) -> bool {
        false
    }
    fn stop(&self, _: Stopped) {}
    fn retire(&self, _: Stopped) {}
    fn begin_task(&self) {}
    fn taken_over(&self) -> Option<Stopped> {
        None
    }
    fn hold(&self, _: bool) {}
}

struct DummyStage;
impl HostStage for DummyStage {
    fn draw(&self, _: &Value) -> Result<Value> {
        Ok(json!({ "status": "done" }))
    }
    fn clear(&self, _: &[String]) -> Result<()> {
        Ok(())
    }
    fn active_summary(&self) -> Option<String> {
        None
    }
}

struct DummyOrb;
impl HostOrbAudio for DummyOrb {
    fn set_orb_state(&self, _: &str, _: Option<&str>) {}
    fn play_pcm(&self, _: &[i16], _: u32) {}
    fn stop_playback(&self) {}
    fn playback_loudness(&self) -> Option<f64> {
        None
    }
    fn take_mic_pcm(&self) -> Vec<i16> {
        Vec::new()
    }
    fn set_mic_enabled(&self, _: bool) {}
}

struct DummyRuntime(HostCapabilities, ModelCatalog);
impl HostRuntime for DummyRuntime {
    fn capabilities(&self) -> &HostCapabilities {
        &self.0
    }
    fn catalog(&self) -> &ModelCatalog {
        &self.1
    }
    fn api_key(&self, provider: &str) -> Option<String> {
        (provider == "google").then(|| "test-key".into())
    }
    fn ui_language(&self) -> String {
        "en".into()
    }
    fn log(&self, _: &str) {}
}

fn make_project() -> Project {
    let transport: Arc<dyn HostTransport> = Arc::new(DummyTransport);
    let catalog = ModelCatalog {
        working: vec![ModelSpec {
            id: "w1".into(),
            api_name: "w1-api".into(),
            provider: "google".into(),
        }],
        ..ModelCatalog::default()
    };
    let host = Host {
        transport: Arc::clone(&transport),
        eyes: Arc::new(DummyEyes),
        hands: Arc::new(DummyHands),
        stage: Arc::new(DummyStage),
        orb_audio: Arc::new(DummyOrb),
        runtime: Arc::new(DummyRuntime(HostCapabilities::default(), catalog)),
    };
    let judge = Judge::new("test-key".into(), transport);
    Project::new(host, judge)
}

fn wait_next(project: &mut Project) -> Move {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(m) = project.next() {
            return m;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for project.next()"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn sample_view() -> Value {
    json!({
        "screen": { "area": { "left": 0, "top": 0, "width": 1080, "height": 2400 }, "number": 1, "count": 1 },
        "front_id": 1,
        "front_title": "Sample",
        "jpeg_b64": STANDARD.encode([0xFF, 0xD8, 0xFF]),
        "notes": "Front: Sample",
        "glance_b64": STANDARD.encode([1, 2, 3]),
        "snapshot": { "windows": [], "handles": [], "tabs": [], "controls": [] }
    })
}

#[test]
fn kotlin_wire_reports_for_every_tool_parse_and_update_project_state() {
    let view = sample_view();
    let done_reports: Vec<(&str, Value)> = vec![
        (
            "steps",
            json!({
                "call": "c-steps",
                "tool": "act",
                "answer": { "finished_steps": 1, "of": 1, "status": "done", "steps": [{ "index": 0, "action": "click", "ok": true, "code": "ok" }] },
                "view": view,
                "pictures": [],
                "resolved_targets": [{ "name": "Open", "kind": "button", "method": "id", "area": { "left": 10, "top": 10, "width": 50, "height": 50 }, "model_point": [35.0, 35.0] }],
                "from_url": "https://example.test",
                "to_url": "https://example.test",
                "new_tab": false
            }),
        ),
        (
            "batch",
            json!({
                "call": "c-batch",
                "tool": "batch",
                "answer": { "finished_steps": 2, "of": 2, "status": "done", "passes": [] },
                "view": view
            }),
        ),
        (
            "look_full",
            json!({
                "call": "c-look-full",
                "tool": "look",
                "answer": { "finished_steps": 1, "of": 1, "status": "done" },
                "view": view
            }),
        ),
        (
            "look_zoom",
            json!({
                "call": "c-look-zoom",
                "tool": "look",
                "answer": { "finished_steps": 1, "of": 1, "notes": ["zoomed into header"], "status": "done", "zoomed": true, "name": "header" },
                "view": view
            }),
        ),
        (
            "read",
            json!({
                "call": "c-read",
                "tool": "read",
                "answer": { "finished_steps": 1, "of": 1, "status": "done", "page_text": { "visible": "hi", "full": "hi", "visible_offset": 0, "total": 2, "truncated": false } }
            }),
        ),
        (
            "program",
            json!({
                "call": "c-program",
                "tool": "run_program",
                "answer": { "finished_steps": 1, "of": 1, "status": "done", "stdout": "ok\n", "stderr": "", "exit_code": 0, "provider": "shizuku_shell" }
            }),
        ),
        (
            "open_url",
            json!({
                "call": "c-url",
                "tool": "open_url",
                "answer": { "finished_steps": 1, "of": 1, "status": "done", "opened_url": "https://example.test" },
                "new_tab": true
            }),
        ),
        (
            "system",
            json!({
                "call": "c-system",
                "tool": "system",
                "answer": { "finished_steps": 1, "of": 1, "status": "done", "volume": 5, "max_volume": 15, "percent": 33 }
            }),
        ),
        (
            "playback",
            json!({
                "call": "c-playback",
                "tool": "playback",
                "answer": { "finished_steps": 1, "of": 1, "status": "done", "action": "pause", "playing": false }
            }),
        ),
        (
            "native",
            json!({
                "call": "c-native",
                "tool": "native",
                "answer": { "finished_steps": 1, "of": 1, "status": "done", "calls": [] }
            }),
        ),
    ];

    for (label, raw) in done_reports {
        let report = serde_json::from_value::<WireReport>(raw)
            .unwrap_or_else(|e| panic!("{label} failed WireReport parse: {e}"))
            .into_report("fallback", label)
            .unwrap();
        let mut project = make_project();
        project.start(
            Task {
                call: "c1".into(),
                goal: "Test task".into(),
                context: String::new(),
                begun: None,
            },
            None,
        );
        assert!(matches!(wait_next(&mut project), Move::Act(_)));
        project.reported(report);
        let ended = project
            .ended()
            .unwrap_or_else(|| panic!("{label} must end as done"));
        assert_eq!(
            ended.answer["status"], "done",
            "{label} must finish as done"
        );
    }

    let mut project = make_project();
    project.start(
        Task {
            call: "c1".into(),
            goal: "Test problem".into(),
            context: String::new(),
            begun: None,
        },
        None,
    );
    assert!(matches!(wait_next(&mut project), Move::Act(_)));
    let problem_report = serde_json::from_value::<WireReport>(json!({
        "call": "c-err",
        "tool": "act",
        "answer": { "finished_steps": 0, "of": 1, "status": "problem", "problem": "target not found", "code": "target_missing" }
    }))
    .unwrap()
    .into_report("c-err", "act")
    .unwrap();
    project.reported(problem_report);
    assert!(
        project.ended().is_none(),
        "problem report must continue to next round"
    );

    let mut project = make_project();
    project.start(
        Task {
            call: "c1".into(),
            goal: "Test stopped".into(),
            context: String::new(),
            begun: None,
        },
        None,
    );
    assert!(matches!(wait_next(&mut project), Move::Act(_)));
    let stopped_report = serde_json::from_value::<WireReport>(json!({
        "call": "c-stop",
        "tool": "act",
        "answer": {
            "finished_steps": 0,
            "of": 2,
            "status": "stopped",
            "because": "the user started speaking",
            "next": "Do not continue on your own."
        }
    }))
    .unwrap()
    .into_report("c-stop", "act")
    .unwrap();
    project.reported(stopped_report);
    let ended = project
        .ended()
        .expect("stopped report must end task immediately");
    assert_eq!(ended.answer["status"], "stopped");
    assert_eq!(ended.answer["because"], "the user started speaking");
}

#[test]
fn vet_resolved_target_wire_codec_round_trips() {
    let raw = json!({
        "goal": "Open item",
        "context": "ctx",
        "front_title": "List",
        "from_url": "https://example.test",
        "asked_target": "Item",
        "resolved": { "name": "Item 1", "kind": "button", "method": "name", "model_point": [100.0, 200.0] },
        "rejected_targets": [],
        "crop_jpeg_b64": STANDARD.encode([0xFF, 0xD8]),
        "pre_vet_answered": true,
        "changes_state": true,
        "was_doubted": false
    });
    let req = serde_json::from_value::<WireVetResolvedTargetRequest>(raw)
        .unwrap()
        .into_vet_request()
        .unwrap();
    assert_eq!(req.goal, "Open item");
    assert_eq!(req.crop_jpeg, Some(vec![0xFF, 0xD8]));
    assert_eq!(
        req.resolved,
        ResolvedTargetInfo {
            name: "Item 1".into(),
            kind: "button".into(),
            method: "name".into(),
            model_point: Some((100.0, 200.0)),
            ..ResolvedTargetInfo::default()
        }
    );

    let verdict = WireVetResolvedTargetVerdict::from(&ResolvedTargetVerdict {
        allowed: false,
        rejected_locally: true,
        reason: Some("rejected".into()),
    });
    assert_eq!(
        verdict,
        WireVetResolvedTargetVerdict::Denied {
            reason: "rejected".into(),
            doubted: false,
        }
    );
}

#[cfg(feature = "jni")]
#[test]
fn jni_host_hands_discards_late_report_from_retired_generation() {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::host_ui::{retire_generation, worker_finish_job, worker_should_run};

    let generation = AtomicU64::new(1);
    let busy_gen = AtomicU64::new(1);
    let reports = Mutex::new(VecDeque::new());

    let job_a_gen = generation.load(Ordering::SeqCst);
    assert!(worker_should_run(job_a_gen, &generation));

    let gen_after_retire = retire_generation(&generation, &busy_gen, &reports);
    assert_eq!(gen_after_retire, 2);
    assert_eq!(busy_gen.load(Ordering::SeqCst), 0);
    assert!(!worker_should_run(job_a_gen, &generation));

    let job_b_gen = generation.load(Ordering::SeqCst);
    busy_gen.store(job_b_gen, Ordering::SeqCst);

    let late_a = Report {
        call: "project".into(),
        tool: "project".into(),
        answer: json!({ "status": "stopped", "because": "old" }),
        view: None,
        pictures: Vec::new(),
        resolved_targets: Vec::new(),
        from_url: None,
        to_url: None,
        new_tab: false,
    };
    assert!(!worker_finish_job(
        job_a_gen,
        &generation,
        &busy_gen,
        &reports,
        late_a
    ));
    assert!(reports.lock().unwrap().is_empty());
    assert_eq!(busy_gen.load(Ordering::SeqCst), job_b_gen);

    let report_b = Report {
        call: "project".into(),
        tool: "project".into(),
        answer: json!({ "status": "done", "finished_steps": 1, "of": 1 }),
        view: None,
        pictures: Vec::new(),
        resolved_targets: Vec::new(),
        from_url: None,
        to_url: None,
        new_tab: false,
    };
    assert!(worker_finish_job(
        job_b_gen,
        &generation,
        &busy_gen,
        &reports,
        report_b
    ));
    assert_eq!(reports.lock().unwrap().len(), 1);
    assert_eq!(busy_gen.load(Ordering::SeqCst), 0);
}
