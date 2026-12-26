//! Pure JSON RPC protocol codec shared between `jni_bridge` and the Android
//! Kotlin host (`ControlCoreNative`). Compiled unconditionally so round-trip
//! unit tests run both with and without `--features jni`.

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use anyhow::{Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::host::{HttpResponse, LivePoll, LiveTransportError, parse_server_frame};
use crate::steps::{Action, Batch, Pass, Passes, Plan, Step, Target};
use crate::types::{
    Area, HostCapabilities, Job, ModelCatalog, PageText, Picture, RejectedTarget, Report,
    ResolvedTargetInfo, Screen, Snapshot, Stopped, View, Work,
};

pub const PROTOCOL_VERSION: i32 = 1;

pub mod ops {
    pub const EYES_SCREEN_IN_USE: &str = "eyes.screen_in_use";
    pub const EYES_LOOK: &str = "eyes.look";
    pub const EYES_GLANCE: &str = "eyes.glance";
    pub const EYES_PICTURE: &str = "eyes.picture";
    pub const EYES_PAGE_TEXT: &str = "eyes.page_text";
    pub const EYES_READ_PAGE: &str = "eyes.read_page";
    pub const EYES_ZOOM: &str = "eyes.zoom";
    pub const EYES_FIND_TARGETS: &str = "eyes.find_targets";
    pub const EYES_WAIT_FOR_REST: &str = "eyes.wait_for_rest";

    pub const HANDS_EXECUTE: &str = "hands.execute";
    pub const HANDS_RETIRE: &str = "hands.retire";
    pub const HANDS_BEGIN_TASK: &str = "hands.begin_task";
    pub const HANDS_HOLD_INPUT: &str = "hands.hold_input";
    pub const HANDS_TAKEN_OVER: &str = "hands.taken_over";
    pub const HANDS_BATCH_PROGRESS: &str = "hands.batch_progress";
    pub const HANDS_NOTE_SHOWN: &str = "hands.note_shown";

    pub const STAGE_SHOW: &str = "stage.show";
    pub const STAGE_ACTIVE_SUMMARY: &str = "stage.active_summary";
    pub const STAGE_CLEAR_MARKS: &str = "stage.clear_marks";
    pub const STAGE_CLEAR_ALL: &str = "stage.clear_all";
    pub const STAGE_SET_JOB: &str = "stage.set_job";
    pub const STAGE_SET_WATCHING: &str = "stage.set_watching";
    pub const STAGE_SET_RESULT: &str = "stage.set_result";
    pub const STAGE_SHOW_HEARD: &str = "stage.show_heard";
    pub const STAGE_SHOW_SAY: &str = "stage.show_say";
    pub const STAGE_HUSH_TEXT: &str = "stage.hush_text";
    pub const STAGE_SET_SWITCHES: &str = "stage.set_switches";

    pub const AUDIO_IS_SPEAKING: &str = "audio.is_speaking";
    pub const AUDIO_SETUP_NOTICE: &str = "audio.setup_notice";
    pub const AUDIO_SPEAK_PCM: &str = "audio.speak_pcm";
    pub const AUDIO_FINISH_SPEECH: &str = "audio.finish_speech";
    pub const AUDIO_PAUSE_SPEECH: &str = "audio.pause_speech";
    pub const AUDIO_HUSH_SPEECH: &str = "audio.hush_speech";

    pub const ORB_SET_STATE: &str = "orb.set_state";
    pub const ORB_SET_SOUND_LEVEL: &str = "orb.set_sound_level";
    pub const ORB_RESTORE_HOME: &str = "orb.restore_home";

    pub const TRANSPORT_HTTP_POST: &str = "transport.http_post";
    pub const TRANSPORT_HTTP_CANCEL: &str = "transport.http_cancel";
    pub const TRANSPORT_GEMINI_STREAM: &str = "transport.gemini_stream";
    pub const TRANSPORT_WS_OPEN: &str = "transport.ws_open";
    pub const TRANSPORT_WS_SEND: &str = "transport.ws_send";
    pub const TRANSPORT_WS_POLL: &str = "transport.ws_poll";
    pub const TRANSPORT_WS_CLOSE: &str = "transport.ws_close";

    pub const RUNTIME_LOG: &str = "runtime.log";
    pub const RUNTIME_CAPTURE_JSON: &str = "runtime.capture_json";
    pub const RUNTIME_CAPTURE_FRAME: &str = "runtime.capture_frame";
    pub const RUNTIME_NOTIFY_FAILURE: &str = "runtime.notify_failure";
    pub const RUNTIME_SESSION_ENDED: &str = "runtime.session_ended";
    pub const RUNTIME_TASK_FINISHED: &str = "runtime.task_finished";
}

/// Host session configuration supplied to `nativeStartSession`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SessionConfig {
    #[serde(default)]
    pub voice: String,
    #[serde(default = "default_true")]
    pub voice_enabled: bool,
    #[serde(default = "default_true")]
    pub mic_enabled: bool,
    #[serde(default = "default_max_command_chars")]
    pub max_command_chars: usize,
    #[serde(default = "default_language")]
    pub ui_language: String,
    #[serde(default)]
    pub verbose_logging: bool,
    #[serde(default)]
    pub text_diagnostics_enabled: bool,
    #[serde(default)]
    pub api_keys: HashMap<String, String>,
    #[serde(default)]
    pub capabilities: HostCapabilities,
    #[serde(default)]
    pub catalog: ModelCatalog,
}

fn default_true() -> bool {
    true
}

fn default_max_command_chars() -> usize {
    4_000
}

fn default_language() -> String {
    "en".to_string()
}

/// Envelope returned by Kotlin's `callHost(op, requestJson, binaryArg)`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RpcEnvelope {
    pub ok: bool,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

pub fn decode_envelope(bytes: &[u8]) -> Result<Value> {
    let env: RpcEnvelope = serde_json::from_slice(bytes)?;
    if env.ok {
        Ok(env.result.unwrap_or(Value::Null))
    } else {
        Err(anyhow!(
            "{}",
            env.error.unwrap_or_else(|| "host call failed".to_string())
        ))
    }
}

pub fn encode_ok(result: Value) -> Vec<u8> {
    serde_json::to_vec(&RpcEnvelope {
        ok: true,
        result: Some(result),
        code: None,
        error: None,
    })
    .unwrap_or_else(|_| br#"{"ok":true,"result":null}"#.to_vec())
}

pub fn encode_err(error: &str) -> Vec<u8> {
    serde_json::to_vec(&RpcEnvelope {
        ok: false,
        result: None,
        code: None,
        error: Some(error.to_string()),
    })
    .unwrap_or_else(|_| br#"{"ok":false,"error":"serialization error"}"#.to_vec())
}

pub fn encode_err_coded(code: &str, error: &str) -> Vec<u8> {
    serde_json::to_vec(&RpcEnvelope {
        ok: false,
        result: None,
        code: Some(code.to_string()),
        error: Some(error.to_string()),
    })
    .unwrap_or_else(|_| {
        br#"{"ok":false,"code":"unavailable","error":"serialization error"}"#.to_vec()
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WirePicture {
    pub label: String,
    pub jpeg_b64: String,
}

impl From<&Picture> for WirePicture {
    fn from(pic: &Picture) -> Self {
        Self {
            label: pic.label.clone(),
            jpeg_b64: STANDARD.encode(&pic.jpeg),
        }
    }
}

impl WirePicture {
    pub fn into_picture(self) -> Result<Picture> {
        Ok(Picture {
            label: self.label,
            jpeg: STANDARD.decode(self.jpeg_b64)?,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WireView {
    pub screen: Screen,
    #[serde(default)]
    pub front_id: u64,
    #[serde(default)]
    pub front_title: String,
    pub jpeg_b64: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub glance_b64: String,
    #[serde(default)]
    pub snapshot: Snapshot,
}

impl From<&View> for WireView {
    fn from(view: &View) -> Self {
        Self {
            screen: view.screen,
            front_id: view.front_id,
            front_title: view.front_title.clone(),
            jpeg_b64: STANDARD.encode(&view.jpeg),
            notes: view.notes.clone(),
            glance_b64: STANDARD.encode(&view.glance),
            snapshot: view.snapshot.clone(),
        }
    }
}

impl WireView {
    pub fn into_view(self) -> Result<View> {
        Ok(View {
            screen: self.screen,
            front_id: self.front_id,
            front_title: self.front_title,
            jpeg: STANDARD.decode(self.jpeg_b64)?,
            notes: self.notes,
            glance: if self.glance_b64.is_empty() {
                Vec::new()
            } else {
                STANDARD.decode(self.glance_b64)?
            },
            snapshot: self.snapshot,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WireHttpResponse {
    pub status: u16,
    pub body: String,
}

impl From<&HttpResponse> for WireHttpResponse {
    fn from(resp: &HttpResponse) -> Self {
        Self {
            status: resp.status,
            body: resp.body.clone(),
        }
    }
}

impl From<WireHttpResponse> for HttpResponse {
    fn from(resp: WireHttpResponse) -> Self {
        Self {
            status: resp.status,
            body: resp.body,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WireLivePoll {
    Frame {
        json: String,
    },
    Closed {
        #[serde(default)]
        code: Option<u16>,
        #[serde(default)]
        reason: String,
    },
    Timeout,
}

impl WireLivePoll {
    pub fn into_live_poll(self) -> Result<LivePoll> {
        match self {
            Self::Frame { json } => {
                let frame = parse_server_frame(&json)?;
                if let Some(error) = frame.server_error() {
                    return Err(anyhow::Error::new(LiveTransportError::from_provider_error(
                        error,
                    )));
                }
                Ok(LivePoll::Frame(Box::new(frame)))
            }
            Self::Closed { code, reason } => Ok(LivePoll::Closed { code, reason }),
            Self::Timeout => Ok(LivePoll::Timeout),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WireReport {
    #[serde(default)]
    pub call: String,
    #[serde(default)]
    pub tool: String,
    pub answer: Value,
    #[serde(default)]
    pub view: Option<WireView>,
    #[serde(default)]
    pub pictures: Vec<WirePicture>,
    #[serde(default)]
    pub resolved_targets: Vec<ResolvedTargetInfo>,
    #[serde(default)]
    pub from_url: Option<String>,
    #[serde(default)]
    pub to_url: Option<String>,
    #[serde(default)]
    pub new_tab: bool,
}

impl WireReport {
    pub fn into_report(self, fallback_call: &str, fallback_tool: &str) -> Result<Report> {
        let view = self.view.map(WireView::into_view).transpose()?;
        let pictures = self
            .pictures
            .into_iter()
            .map(WirePicture::into_picture)
            .collect::<Result<Vec<_>>>()?;
        Ok(Report {
            call: if self.call.is_empty() {
                fallback_call.to_string()
            } else {
                self.call
            },
            tool: if self.tool.is_empty() {
                fallback_tool.to_string()
            } else {
                self.tool
            },
            answer: self.answer,
            view,
            pictures,
            resolved_targets: self.resolved_targets,
            from_url: self.from_url,
            to_url: self.to_url,
            new_tab: self.new_tab,
        })
    }
}

pub fn serialize_job(job: &Job, dispatch_generation: u64) -> Value {
    json!({
        "generation": dispatch_generation,
        "call": job.call,
        "tool": job.tool,
        "goal": job.goal,
        "work": serialize_work(&job.work),
        "rejected_targets": job.rejected_targets,
        "pre_vet_answered": job.pre_vet_answered,
        "changes_state": job.changes_state,
        "resolved_doubted": job.resolved_doubted,
    })
}

pub fn serialize_work(work: &Work) -> Value {
    match work {
        Work::Steps(plan) => json!({ "kind": "steps", "plan": serialize_plan(plan) }),
        Work::Batch(batch) => json!({ "kind": "batch", "batch": serialize_batch(batch) }),
        Work::Look(req) => json!({ "kind": "look", "request": req }),
        Work::Read(passage) => json!({ "kind": "read", "passage": passage }),
        Work::Playback(req) => json!({
            "kind": "playback",
            "action": req.action,
            "player": req.player,
        }),
        Work::Program(req) => json!({ "kind": "program", "request": req }),
        Work::Native(calls) => json!({ "kind": "native", "calls": calls }),
        Work::OpenUrl(url) => json!({ "kind": "open_url", "url": url }),
        Work::System(req) => json!({ "kind": "system", "request": req }),
    }
}

pub fn serialize_plan(plan: &Plan) -> Value {
    json!({
        "app": plan.app,
        "steps": plan.steps.iter().map(serialize_step).collect::<Vec<_>>(),
    })
}

fn serialize_batch(batch: &Batch) -> Value {
    let passes = match &batch.passes {
        Passes::Rows(rows) => json!({
            "kind": "rows",
            "passes": rows.iter().map(|p: &Pass| json!({
                "label": p.label,
                "steps": p.steps.iter().map(serialize_step).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        }),
        Passes::Every { which, steps, most } => json!({
            "kind": "every",
            "name": which.name,
            "control_kind": which.kind,
            "within": which.within,
            "most": most,
            "steps": steps.iter().map(serialize_step).collect::<Vec<_>>(),
        }),
    };
    json!({
        "app": batch.app,
        "after_each": batch.after_each,
        "passes": passes,
    })
}

fn serialize_target(target: &Target) -> Value {
    json!({
        "id": target.id,
        "name": target.name,
        "point": target.point.map(|(x, y)| json!([x, y])),
    })
}

fn serialize_step(step: &Step) -> Value {
    let action = match &step.action {
        Action::Click { button, times } => {
            json!({ "kind": "click", "button": button, "times": times })
        }
        Action::Switch { on } => json!({ "kind": "switch", "on": on }),
        Action::Type { text, replace } => {
            json!({ "kind": "type", "text": text, "replace": replace })
        }
        Action::Press { keys, .. } => json!({ "kind": "press", "keys": keys }),
        Action::Scroll { direction, notches } => {
            json!({ "kind": "scroll", "direction": direction, "notches": notches })
        }
        Action::ScrollTo { words } => json!({ "kind": "scroll_to", "words": words }),
        Action::KeepScrolling { direction, speed } => {
            json!({ "kind": "keep_scrolling", "direction": direction, "speed": speed })
        }
        Action::Hover => json!({ "kind": "hover" }),
        Action::Drag { to } => json!({ "kind": "drag", "to": serialize_target(to) }),
        Action::MovePath {
            points,
            hold_button,
            duration_ms,
        } => json!({
            "kind": "move_path",
            "points": points.iter().map(|(x, y)| json!([x, y])).collect::<Vec<_>>(),
            "hold_button": hold_button,
            "duration_ms": duration_ms,
        }),
        Action::MoveRelative {
            dx,
            dy,
            hold_button,
            duration_ms,
        } => json!({
            "kind": "move_relative",
            "dx": dx,
            "dy": dy,
            "hold_button": hold_button,
            "duration_ms": duration_ms,
        }),
        Action::MouseDown { button } => json!({ "kind": "mouse_down", "button": button }),
        Action::MouseUp { button } => json!({ "kind": "mouse_up", "button": button }),
        Action::HoldKey {
            keys, duration_ms, ..
        } => json!({ "kind": "hold_key", "keys": keys, "duration_ms": duration_ms }),
        Action::Open { what, also } => json!({ "kind": "open", "what": what, "also": also }),
        Action::SwitchTo { window } => json!({ "kind": "switch_to", "window": window }),
        Action::SelectTab { tab, window } => {
            json!({ "kind": "select_tab", "tab": tab, "window": window })
        }
        Action::CloseTab { tab, window } => {
            json!({ "kind": "close_tab", "tab": tab, "window": window })
        }
        Action::WaitFor { seconds } => json!({ "kind": "wait_for", "seconds": seconds }),
        Action::ReadText { words } => json!({ "kind": "read_text", "words": words }),
        Action::PointAt => json!({ "kind": "point_at" }),
    };
    json!({
        "action": action,
        "target": serialize_target(&step.target),
        "optional": step.is_optional,
    })
}

pub fn decode_stopped(raw: &str) -> Stopped {
    match raw.trim() {
        "escape_pressed" => Stopped::EscapePressed,
        "mouse_moved" => Stopped::MouseMoved,
        "pressed_stop" => Stopped::PressedStop,
        "user_spoke" => Stopped::UserSpoke,
        _ => Stopped::Withdrawn,
    }
}

pub fn encode_pcm16_le(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

pub fn decode_pcm16_le(bytes: &[u8]) -> Vec<i16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| i16::from_le_bytes(pair))
        .collect()
}

pub fn decode_page_text(value: Value) -> Result<Option<PageText>> {
    if value.is_null() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_value(value)?))
}

pub fn decode_rejected_targets(value: Value) -> Result<Vec<RejectedTarget>> {
    Ok(serde_json::from_value(value)?)
}

pub fn encode_area_box(screen: Screen, area: Area) -> [f64; 4] {
    let (l, t) = screen.to_model((area.left, area.top));
    let (r, b) = screen.to_model((area.right(), area.bottom()));
    [f64::from(l), f64::from(t), f64::from(r), f64::from(b)]
}

pub fn resolve_ws_socket_id(response: &Value, requested_socket_id: u64) -> u64 {
    response
        .get("socket_id")
        .and_then(Value::as_u64)
        .unwrap_or(requested_socket_id)
}

pub fn validate_non_empty_utf8(bytes: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(bytes)?.trim().to_string();
    if text.is_empty() {
        bail!("text is empty");
    }
    Ok(text)
}
