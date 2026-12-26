//! JNI host adapters for `HostHands`, `HostStage`, `HostOrbAudio`, and `HostRuntime`.
//!
//! No Rust `Mutex` is ever held across a JNI call.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::host_impl::JniCallback;
use super::protocol::{
    SessionConfig, WireReport, decode_stopped, encode_pcm16_le, ops, serialize_job,
};
use crate::host::{HostHands, HostOrbAudio, HostRuntime, HostStage};
use crate::types::{HostCapabilities, Job, ModelCatalog, Report, Stopped, View};

pub(crate) struct UiAdapters {
    pub hands: Arc<dyn HostHands>,
    pub stage: Arc<dyn HostStage>,
    pub orb_audio: Arc<dyn HostOrbAudio>,
    pub runtime: Arc<dyn HostRuntime>,
    pub hands_generation: Arc<AtomicU64>,
}

pub(crate) fn build_ui_adapters(cb: JniCallback, cfg: SessionConfig) -> UiAdapters {
    let hands = Arc::new(JniHostHands::new(cb.clone()));
    let hands_generation = hands.generation();
    UiAdapters {
        hands,
        stage: Arc::new(JniHostStage { cb: cb.clone() }),
        orb_audio: Arc::new(JniHostOrbAudio { cb: cb.clone() }),
        runtime: Arc::new(JniHostRuntime { cb, cfg }),
        hands_generation,
    }
}

struct JniHostHands {
    cb: JniCallback,
    tx: Sender<(u64, Job)>,
    generation: Arc<AtomicU64>,
    busy_gen: Arc<AtomicU64>,
    reports: Arc<Mutex<VecDeque<Report>>>,
}

impl JniHostHands {
    fn new(cb: JniCallback) -> Self {
        let (tx, rx) = channel::<(u64, Job)>();
        let generation = Arc::new(AtomicU64::new(1));
        let busy_gen = Arc::new(AtomicU64::new(0));
        let reports = Arc::new(Mutex::new(VecDeque::new()));
        let worker_cb = cb.clone();
        let worker_generation = Arc::clone(&generation);
        let worker_busy_gen = Arc::clone(&busy_gen);
        let worker_reports = Arc::clone(&reports);
        std::thread::spawn(move || {
            while let Ok((job_gen, job)) = rx.recv() {
                if !worker_should_run(job_gen, &worker_generation) {
                    let _ = worker_busy_gen.compare_exchange(
                        job_gen,
                        0,
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                    );
                    continue;
                }
                let payload = serialize_job(&job, job_gen);
                let report = execute_wire_job(&job, &payload, |p| {
                    worker_cb.call_host(ops::HANDS_EXECUTE, p, None)
                });
                worker_finish_job(
                    job_gen,
                    &worker_generation,
                    &worker_busy_gen,
                    &worker_reports,
                    report,
                );
            }
        });
        Self {
            cb,
            tx,
            generation,
            busy_gen,
            reports,
        }
    }

    fn generation(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.generation)
    }
}

pub(crate) fn retire_generation(
    generation: &AtomicU64,
    busy_gen: &AtomicU64,
    reports: &Mutex<VecDeque<Report>>,
) -> u64 {
    let prev = generation.fetch_add(1, Ordering::SeqCst);
    let _ = busy_gen.compare_exchange(prev, 0, Ordering::SeqCst, Ordering::SeqCst);
    if let Ok(mut queue) = reports.lock() {
        queue.clear();
    }
    prev + 1
}

pub(crate) fn retired_payload(why: Stopped, new_generation: u64) -> Value {
    json!({
        "reason": why,
        "generation": new_generation.saturating_sub(1),
    })
}

pub(crate) fn task_finished_payload(goal_id: Option<u64>, status: &str, summary: &str) -> Value {
    json!({
        "goal_id": goal_id,
        "status": status,
        "summary": summary,
    })
}

pub(crate) fn execute_wire_job(
    job: &Job,
    payload: &Value,
    call: impl FnOnce(&Value) -> Result<Value>,
) -> Report {
    match call(payload) {
        Ok(val) => serde_json::from_value::<WireReport>(val)
            .map_err(anyhow::Error::from)
            .and_then(|w| w.into_report(&job.call, &job.tool))
            .unwrap_or_else(|e| error_report(job, format!("bad report: {e:#}"))),
        Err(e) => error_report(job, format!("{e:#}")),
    }
}

pub(crate) fn worker_should_run(job_gen: u64, generation: &AtomicU64) -> bool {
    job_gen == generation.load(Ordering::SeqCst)
}

pub(crate) fn worker_finish_job(
    job_gen: u64,
    generation: &AtomicU64,
    busy_gen: &AtomicU64,
    reports: &Mutex<VecDeque<Report>>,
    report: Report,
) -> bool {
    let pushed = if let Ok(mut queue) = reports.lock() {
        if job_gen == generation.load(Ordering::SeqCst) {
            queue.push_back(report);
            true
        } else {
            false
        }
    } else {
        false
    };
    let _ = busy_gen.compare_exchange(job_gen, 0, Ordering::SeqCst, Ordering::SeqCst);
    pushed
}

fn error_report(job: &Job, problem: String) -> Report {
    Report {
        call: job.call.clone(),
        tool: job.tool.clone(),
        answer: json!({ "status": "problem", "problem": problem }),
        view: None,
        pictures: Vec::new(),
        resolved_targets: Vec::new(),
        from_url: None,
        to_url: None,
        new_tab: false,
    }
}

impl HostHands for JniHostHands {
    fn submit(&self, job: Job) {
        let current_gen = self.generation.load(Ordering::SeqCst);
        self.busy_gen.store(current_gen, Ordering::SeqCst);
        if self.tx.send((current_gen, job)).is_err() {
            let _ =
                self.busy_gen
                    .compare_exchange(current_gen, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
    }

    fn next_report(&self) -> Option<Report> {
        self.reports.lock().ok().and_then(|mut q| q.pop_front())
    }

    fn is_busy(&self) -> bool {
        let active = self.busy_gen.load(Ordering::SeqCst);
        active != 0 && active == self.generation.load(Ordering::SeqCst)
    }

    fn stop(&self, why: Stopped) {
        self.retire(why);
    }

    fn retire(&self, why: Stopped) {
        let new_gen = retire_generation(&self.generation, &self.busy_gen, &self.reports);
        let _ = self
            .cb
            .call_host(ops::HANDS_RETIRE, &retired_payload(why, new_gen), None);
    }

    fn begin_task(&self) {
        let _ = self.cb.call_host(ops::HANDS_BEGIN_TASK, &json!({}), None);
    }

    fn taken_over(&self) -> Option<Stopped> {
        let val = self
            .cb
            .call_host(ops::HANDS_TAKEN_OVER, &json!({}), None)
            .ok()?;
        val.get("reason")
            .and_then(Value::as_str)
            .map(decode_stopped)
    }

    fn hold(&self, held: bool) {
        let _ = self
            .cb
            .call_host(ops::HANDS_HOLD_INPUT, &json!({ "held": held }), None);
    }

    fn batch_progress(&self) -> Option<String> {
        let val = self
            .cb
            .call_host(ops::HANDS_BATCH_PROGRESS, &json!({}), None)
            .ok()?;
        val.get("progress")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    fn note_shown(&self, view: Option<&View>) {
        // Omit full JPEG bytes to keep JNI payloads lightweight while remaining WireView-compatible.
        let payload = match view {
            Some(v) => json!({
                "view": {
                    "screen": v.screen,
                    "front_id": v.front_id,
                    "front_title": v.front_title,
                    "jpeg_b64": "",
                    "notes": "",
                    "glance_b64": STANDARD.encode(&v.glance),
                    "snapshot": v.snapshot,
                }
            }),
            None => json!({ "view": Value::Null }),
        };
        self.cb.emit_json(ops::HANDS_NOTE_SHOWN, &payload);
    }
}

struct JniHostStage {
    cb: JniCallback,
}

impl HostStage for JniHostStage {
    fn draw(&self, request: &Value) -> Result<Value> {
        self.cb.call_host(ops::STAGE_SHOW, request, None)
    }

    fn clear(&self, ids: &[String]) -> Result<()> {
        self.cb
            .emit_json(ops::STAGE_CLEAR_MARKS, &json!({ "ids": ids }));
        Ok(())
    }

    fn active_summary(&self) -> Option<String> {
        self.cb
            .call_host(ops::STAGE_ACTIVE_SUMMARY, &json!({}), None)
            .ok()
            .and_then(|v| v.get("summary").and_then(Value::as_str).map(str::to_string))
    }

    fn clear_marks(&self) {
        self.cb.emit_json(ops::STAGE_CLEAR_MARKS, &json!({}));
    }

    fn clear_all(&self) {
        self.cb.emit_json(ops::STAGE_CLEAR_ALL, &json!({}));
    }

    fn set_job(&self, label: Option<&str>) {
        self.cb
            .emit_json(ops::STAGE_SET_JOB, &json!({ "label": label }));
    }

    fn set_watching(&self, watching: bool) {
        self.cb
            .emit_json(ops::STAGE_SET_WATCHING, &json!({ "watching": watching }));
    }

    fn set_result(&self, text: &str) {
        self.cb
            .emit_json(ops::STAGE_SET_RESULT, &json!({ "text": text }));
    }

    fn show_heard(&self, text: &str) {
        self.cb
            .emit_json(ops::STAGE_SHOW_HEARD, &json!({ "text": text }));
    }

    fn show_say(&self, text: &str) {
        self.cb
            .emit_json(ops::STAGE_SHOW_SAY, &json!({ "text": text }));
    }

    fn hush_text(&self, after_ms: u32) {
        self.cb
            .emit_json(ops::STAGE_HUSH_TEXT, &json!({ "after_ms": after_ms }));
    }

    fn set_switches(&self, voice_on: bool, ear_on: bool) {
        self.cb.emit_json(
            ops::STAGE_SET_SWITCHES,
            &json!({ "voice_on": voice_on, "ear_on": ear_on }),
        );
    }
}

struct JniHostOrbAudio {
    cb: JniCallback,
}

impl HostOrbAudio for JniHostOrbAudio {
    fn set_orb_state(&self, state: &str, caption: Option<&str>) {
        self.cb.emit_json(
            ops::ORB_SET_STATE,
            &json!({ "state": state, "caption": caption }),
        );
    }

    fn play_pcm(&self, pcm16: &[i16], _sample_rate: u32) {
        let bytes = encode_pcm16_le(pcm16);
        self.cb.emit_event(ops::AUDIO_SPEAK_PCM, &bytes);
    }

    fn stop_playback(&self) {
        self.cb.emit_json(ops::AUDIO_HUSH_SPEECH, &json!({}));
    }

    fn playback_loudness(&self) -> Option<f64> {
        let val = self
            .cb
            .call_host(ops::AUDIO_IS_SPEAKING, &json!({}), None)
            .ok()?;
        val.get("loudness").and_then(Value::as_f64)
    }

    fn take_mic_pcm(&self) -> Vec<i16> {
        Vec::new()
    }

    fn set_mic_enabled(&self, _enabled: bool) {}

    fn set_sound_level(&self, level: f32) {
        self.cb
            .emit_json(ops::ORB_SET_SOUND_LEVEL, &json!({ "level": level }));
    }

    fn finish_speech(&self) {
        self.cb.emit_json(ops::AUDIO_FINISH_SPEECH, &json!({}));
    }

    fn pause_speech(&self, paused: bool) {
        self.cb
            .emit_json(ops::AUDIO_PAUSE_SPEECH, &json!({ "paused": paused }));
    }

    fn is_speaking(&self) -> bool {
        self.cb
            .call_host(ops::AUDIO_IS_SPEAKING, &json!({}), None)
            .ok()
            .and_then(|v| v.get("speaking").and_then(Value::as_bool))
            .unwrap_or(false)
    }

    fn restore_home(&self) {
        self.cb.emit_json(ops::ORB_RESTORE_HOME, &json!({}));
    }
}

struct JniHostRuntime {
    cb: JniCallback,
    cfg: SessionConfig,
}

impl HostRuntime for JniHostRuntime {
    fn capabilities(&self) -> &HostCapabilities {
        &self.cfg.capabilities
    }

    fn catalog(&self) -> &ModelCatalog {
        &self.cfg.catalog
    }

    fn api_key(&self, provider: &str) -> Option<String> {
        self.cfg
            .api_keys
            .get(provider)
            .cloned()
            .filter(|k| !k.trim().is_empty())
    }

    fn ui_language(&self) -> String {
        if self.cfg.ui_language.trim().is_empty() {
            "en".to_string()
        } else {
            self.cfg.ui_language.clone()
        }
    }

    fn log(&self, line: &str) {
        self.cb
            .emit_json(ops::RUNTIME_LOG, &json!({ "line": line }));
    }

    fn verbose_logging(&self) -> bool {
        self.cfg.verbose_logging
    }

    fn text_diagnostics_enabled(&self) -> bool {
        self.cfg.text_diagnostics_enabled
    }

    fn setup_notice(&self) -> Option<String> {
        self.cb
            .call_host(ops::AUDIO_SETUP_NOTICE, &json!({}), None)
            .ok()
            .and_then(|v| v.get("notice").and_then(Value::as_str).map(str::to_string))
    }

    fn notify_session_ended(&self, reason: &str) {
        self.cb
            .emit_json(ops::RUNTIME_SESSION_ENDED, &json!({ "reason": reason }));
    }

    fn notify_task_finished(&self, goal_id: Option<u64>, status: &str, summary: &str) {
        self.cb.emit_json(
            ops::RUNTIME_TASK_FINISHED,
            &task_finished_payload(goal_id, status, summary),
        );
    }

    fn emit_capture_json(
        &self,
        turn: usize,
        elapsed_ms: u64,
        batch: usize,
        kind: &str,
        payload: &Value,
    ) {
        self.cb.emit_json(
            ops::RUNTIME_CAPTURE_JSON,
            &json!({
                "turn": turn,
                "elapsed_ms": elapsed_ms,
                "batch": batch,
                "kind": kind,
                "payload": payload,
            }),
        );
    }

    fn emit_capture_frame(
        &self,
        turn: usize,
        elapsed_ms: u64,
        batch: usize,
        source: &str,
        jpeg: &[u8],
        notes: Option<&str>,
    ) {
        self.cb.emit_json(
            ops::RUNTIME_CAPTURE_FRAME,
            &json!({
                "turn": turn,
                "elapsed_ms": elapsed_ms,
                "batch": batch,
                "source": source,
                "jpeg_b64": STANDARD.encode(jpeg),
                "notes": notes,
            }),
        );
    }

    fn notify_user(&self, level: &str, message: &str) {
        self.cb.emit_json(
            ops::RUNTIME_NOTIFY_FAILURE,
            &json!({ "level": level, "message": message }),
        );
    }
}
