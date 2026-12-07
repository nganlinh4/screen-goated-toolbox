//! Structured Computer Control breadcrumbs and bounded JSONL session telemetry.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

mod diagnostics;
mod privacy;
mod storage;
pub(super) use diagnostics::{diagnostic, human};
#[path = "telemetry_retention.rs"]
mod retention;
mod writer;

static START: OnceLock<Instant> = OnceLock::new();
static TURN_ID: AtomicU64 = AtomicU64::new(0);
static STEP_ID: AtomicU64 = AtomicU64::new(0);
static UTTERANCE_ID: AtomicU64 = AtomicU64::new(0);
static FRAME_ID: AtomicU64 = AtomicU64::new(0);
static ARTIFACT_ID: AtomicU64 = AtomicU64::new(0);
static SESSION_SEQUENCE: AtomicU64 = AtomicU64::new(0);
static SESSION: OnceLock<Mutex<SessionState>> = OnceLock::new();
static WRITE_LOCK: OnceLock<Mutex<writer::Writers>> = OnceLock::new();

pub(super) fn with_closed_writers<T>(operation: impl FnOnce() -> T) -> T {
    let mut writers = WRITE_LOCK
        .get_or_init(|| Mutex::new(writer::Writers::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *writers = writer::Writers::default();
    operation()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ActionTrace {
    pub action_id: u64,
    pub turn_id: u64,
}

struct SessionState {
    id: String,
    trace_dir: PathBuf,
    claimed: bool,
    start_recorded: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Privacy {
    Safe,
    /// Non-transcript content that is useful inside the per-session trace but
    /// must never be copied into the rolling global diagnostics file.
    Sensitive,
    /// User-visible user/assistant transcript content. Like `Sensitive`, this
    /// remains in the per-session trace only.
    UserText,
}

impl Privacy {
    fn as_str(self) -> &'static str {
        match self {
            Privacy::Safe => "safe",
            Privacy::Sensitive => "sensitive",
            Privacy::UserText => "user_text",
        }
    }

    fn may_write_global(self) -> bool {
        matches!(self, Privacy::Safe)
    }
}

pub(super) fn session_id() -> String {
    session_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .id
        .clone()
}

/// Stable artifact directory for this process's Computer Control session.
/// `CC_TRACE_DIR` names the root; the session id is always appended so two
/// launches can never overwrite one another's evidence.
pub(super) fn trace_dir() -> PathBuf {
    session_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .trace_dir
        .clone()
}

/// Claim a fresh trace context for a new `Brain`. A lazily-created, unclaimed
/// context is reused so the initial snapshot cannot land in a different folder.
pub(super) fn begin_session() {
    let mut state = session_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let replacing_previous = state.claimed;
    if replacing_previous {
        *state = new_session_state();
    }
    state.claimed = true;
    drop(state);
    if replacing_previous {
        TURN_ID.store(0, Ordering::SeqCst);
        STEP_ID.store(0, Ordering::SeqCst);
        UTTERANCE_ID.store(0, Ordering::SeqCst);
        FRAME_ID.store(0, Ordering::SeqCst);
        ARTIFACT_ID.store(0, Ordering::SeqCst);
    }
}

pub(super) fn start_turn(reason: &str) -> u64 {
    let id = TURN_ID.fetch_add(1, Ordering::SeqCst) + 1;
    event(
        "turn_start",
        "runtime",
        Privacy::Safe,
        json!({"turn_id": id, "reason": reason}),
    );
    id
}

pub(super) fn current_turn() -> u64 {
    TURN_ID.load(Ordering::SeqCst)
}

pub(super) fn record_session_start(fields: Value) {
    let should_record = {
        let mut state = session_state()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let should_record = !state.start_recorded;
        state.start_recorded = true;
        should_record
    };
    if should_record {
        event("session_start", "runtime", Privacy::UserText, fields);
    }
}

pub(super) fn record_model_setup(setup: &Value, stage: &str) {
    let declarations = setup
        .pointer("/setup/tools")
        .and_then(Value::as_array)
        .and_then(|tools| {
            tools
                .iter()
                .find_map(|tool| tool.get("functionDeclarations"))
        })
        .and_then(Value::as_array);
    let function_count = declarations.map_or(0, Vec::len);
    let dynamic_function_count = declarations.map_or(0, |items| {
        items
            .iter()
            .filter(|item| {
                item.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| name.starts_with("mcp__"))
            })
            .count()
    });
    let built_in_function_count = function_count.saturating_sub(dynamic_function_count);
    let declaration_bytes = declarations
        .and_then(|items| serde_json::to_vec(items).ok())
        .map_or(0, |bytes| bytes.len());
    let instruction_bytes = setup
        .pointer("/setup/systemInstruction")
        .and_then(|value| serde_json::to_vec(value).ok())
        .map_or(0, |bytes| bytes.len());
    let encoded = serde_json::to_vec(setup).unwrap_or_default();
    event(
        "model_setup",
        "runtime",
        Privacy::Safe,
        json!({
            "stage": stage,
            "model": setup.pointer("/setup/model"),
            "function_count": function_count,
            "built_in_function_count": built_in_function_count,
            "dynamic_function_count": dynamic_function_count,
            "declaration_bytes": declaration_bytes,
            "instruction_bytes": instruction_bytes,
            "setup_bytes": encoded.len(),
            "setup_fingerprint": format!("fnv1a64:{:016x}", fnv1a64(&encoded)),
            "thinking_level": setup.pointer("/setup/generationConfig/thinkingConfig/thinkingLevel"),
            "max_output_tokens": setup.pointer("/setup/generationConfig/maxOutputTokens"),
            "search_enabled": setup.pointer("/setup/tools").and_then(Value::as_array)
                .is_some_and(|tools| tools.iter().any(|tool| tool.get("googleSearch").is_some())),
        }),
    );
}

pub(super) fn next_step(tool: &str) -> ActionTrace {
    let id = STEP_ID.fetch_add(1, Ordering::SeqCst) + 1;
    let trace = ActionTrace {
        action_id: id,
        turn_id: current_turn(),
    };
    event_for_action(
        "step_start",
        "tool",
        Privacy::Safe,
        trace,
        json!({"step_id": id, "action_id": id, "tool": tool}),
    );
    trace
}

/// Bind execution to the turn/action created by [`next_step`]. The action
/// worker is on another thread, so a thread-local or `current_turn()` lookup is
/// not sufficient: barge-in may advance the global turn while input is still in
/// flight. The newest pending action is the owner.
pub(super) fn claim_action(dispatch_tool: &str) -> ActionTrace {
    let id = STEP_ID.fetch_add(1, Ordering::SeqCst) + 1;
    let trace = ActionTrace {
        action_id: id,
        turn_id: current_turn(),
    };
    event_for_action(
        "action_dispatch",
        "tool",
        Privacy::Safe,
        trace,
        json!({
            "requested_tool": dispatch_tool,
            "dispatch_tool": dispatch_tool,
            "source": "dispatch_fallback",
        }),
    );
    trace
}

pub(super) fn next_utterance(reason: &str) -> u64 {
    let id = UTTERANCE_ID.fetch_add(1, Ordering::SeqCst) + 1;
    event(
        "utterance_start",
        "speech",
        Privacy::Safe,
        json!({"utterance_id": id, "reason": reason, "turn_id": current_turn()}),
    );
    id
}

pub(super) fn next_frame(reason: &str) -> u64 {
    next_frame_for(reason, None)
}

pub(super) fn next_frame_for(reason: &str, action: Option<ActionTrace>) -> u64 {
    let id = FRAME_ID.fetch_add(1, Ordering::SeqCst) + 1;
    event_with_context(
        "frame",
        "capture",
        Privacy::Safe,
        action,
        json!({"frame_id": id, "reason": reason}),
    );
    id
}

pub(super) fn next_artifact_id() -> u64 {
    ARTIFACT_ID.fetch_add(1, Ordering::SeqCst) + 1
}

pub(super) struct FrameReady<'a> {
    pub turn_id: u64,
    pub frame_id: u64,
    pub reason: &'a str,
    pub capture_ms: u128,
    pub encode_ms: u128,
    pub byte_count: usize,
    pub target: Option<&'a str>,
    pub view: [i32; 4],
    pub window_title: &'a str,
    pub artifact_path: Option<&'a str>,
}

pub(super) fn frame_ready(frame: FrameReady<'_>) {
    event_for_turn(
        "frame_ready",
        "capture",
        Privacy::Safe,
        frame.turn_id,
        json!({
            "frame_id": frame.frame_id,
            "reason": frame.reason,
            "capture_ms": frame.capture_ms,
            "encode_ms": frame.encode_ms,
            "byte_count": frame.byte_count,
            "target": frame.target,
            "view": frame.view,
            "window_title": frame.window_title,
            "artifact_path": frame.artifact_path,
            "turn_id": frame.turn_id,
        }),
    );
}

pub(super) fn event_for_turn(
    event: &'static str,
    component: &'static str,
    privacy: Privacy,
    turn_id: u64,
    fields: Value,
) {
    let fields = privacy::sanitize_safe_fields(privacy, fields);
    let record = json!({
        "session_id": session_id(),
        "turn_id": turn_id,
        "action_id": Value::Null,
        "event": event,
        "component": component,
        "privacy": privacy.as_str(),
        "fields": fields,
    });
    write_jsonl(record, privacy);
}

pub(super) fn event(event: &'static str, component: &'static str, privacy: Privacy, fields: Value) {
    event_with_context(event, component, privacy, None, fields);
}

pub(super) fn event_for_action(
    event: &'static str,
    component: &'static str,
    privacy: Privacy,
    action: ActionTrace,
    fields: Value,
) {
    event_with_context(event, component, privacy, Some(action), fields);
}

fn event_with_context(
    event: &'static str,
    component: &'static str,
    privacy: Privacy,
    action: Option<ActionTrace>,
    fields: Value,
) {
    write_jsonl(
        event_record(event, component, privacy, action, fields),
        privacy,
    );
}

fn event_record(
    event: &'static str,
    component: &'static str,
    privacy: Privacy,
    action: Option<ActionTrace>,
    fields: Value,
) -> Value {
    let fields = privacy::sanitize_safe_fields(privacy, fields);
    json!({
        "session_id": session_id(),
        "turn_id": action.map_or_else(current_turn, |trace| trace.turn_id),
        "action_id": action.map(|trace| trace.action_id),
        "event": event,
        "component": component,
        "privacy": privacy.as_str(),
        "fields": fields,
    })
}

/// Content-free JSON diagnostics for values that may contain commands,
/// clipboard text, page content, paths, URLs, or provider output.
pub(super) fn value_metadata(value: &Value) -> Value {
    privacy::value_metadata(value)
}

pub(super) fn tool_result(
    action: ActionTrace,
    tool: &str,
    step: usize,
    duration_ms: u128,
    ok: Option<bool>,
    fields: Value,
) {
    event_for_action(
        "tool_result",
        "tool",
        Privacy::Sensitive,
        action,
        json!({
            "tool": tool,
            "step": step,
            "duration_ms": duration_ms,
            "ok": ok,
            "fields": fields,
        }),
    );
}

/// Add immutable correlation metadata to an artifact-side JSONL record. Common
/// fields are inserted last so a caller cannot accidentally spoof the ids.
pub(super) fn artifact_record(
    record_type: &str,
    record_id: u64,
    action: Option<ActionTrace>,
    fields: Value,
) -> Value {
    let mut object = match fields {
        Value::Object(object) => object,
        value => serde_json::Map::from_iter([("value".to_string(), value)]),
    };
    object.insert("ts_ms".to_string(), json!(unix_ms()));
    object.insert("mono_ms".to_string(), json!(mono_ms()));
    object.insert("session_id".to_string(), json!(session_id()));
    object.insert(
        "turn_id".to_string(),
        json!(action.map_or_else(current_turn, |trace| trace.turn_id)),
    );
    object.insert(
        "action_id".to_string(),
        json!(action.map(|trace| trace.action_id)),
    );
    object.insert("record_type".to_string(), json!(record_type));
    object.insert("record_id".to_string(), json!(record_id));
    Value::Object(object)
}

pub(super) fn artifact_write_failed(
    kind: &str,
    path: &Path,
    action: Option<ActionTrace>,
    error: &dyn std::fmt::Display,
) {
    let path = artifact_path(path);
    human(
        "cc-telemetry",
        format!("failed to write {kind} artifact (details kept in session trace)"),
    );
    event_with_context(
        "artifact_write_failed",
        "artifact",
        Privacy::Safe,
        action,
        json!({"kind": kind, "artifact_path": path, "error": error.to_string()}),
    );
}

pub(super) fn typed_error(code: &str, component: &'static str, message: &str, fields: Value) {
    event(
        "typed_error",
        component,
        Privacy::Safe,
        json!({"code": code, "message": message, "fields": fields}),
    );
}

/// A safe, bounded failure reason for records whose error text is redacted.
pub(super) fn failure_kind_code(error: &anyhow::Error) -> &'static str {
    crate::user_failure::failure_kind(error).code()
}

pub(super) fn typed_error_for_action(
    code: &str,
    component: &'static str,
    message: &str,
    action: ActionTrace,
    fields: Value,
) {
    event_for_action(
        "typed_error",
        component,
        Privacy::Safe,
        action,
        json!({"code": code, "message": message, "fields": fields}),
    );
}

fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

fn mono_ms() -> u128 {
    START.get_or_init(Instant::now).elapsed().as_millis()
}

fn write_jsonl(record: Value, privacy: Privacy) {
    if cfg!(test) {
        return;
    }
    super::session_retention::persist(|| write_jsonl_retained(record, privacy));
}

fn write_jsonl_retained(mut record: Value, privacy: Privacy) {
    let mut writers = WRITE_LOCK
        .get_or_init(|| Mutex::new(writer::Writers::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Sampling before this lock lets a preempted producer write an older
    // timestamp after a newer record. Stamp at the serialization boundary so
    // JSONL order and monotonic time describe the same event order.
    stamp_for_serialized_write(&mut record, unix_ms(), mono_ms());
    let mut global = crate::paths::app_sgt_dir();
    global.push("logs");
    global.push("cc-events.jsonl");
    let session = trace_dir().join("events.jsonl");
    let encoded = privacy::encode_records(&record, privacy);
    if let Some(global_record) = encoded.global
        && let Err(error) = writers.append(&global, global_record.as_bytes(), true)
    {
        report_telemetry_failure(&global, &error);
    }
    if let Err(error) = writers.append(&session, encoded.session.as_bytes(), false) {
        report_telemetry_failure(&session, &error);
    }
}

fn stamp_for_serialized_write(record: &mut Value, ts_ms: u128, mono_ms: u128) {
    if let Value::Object(object) = record {
        object.insert("ts_ms".to_string(), json!(ts_ms));
        object.insert("mono_ms".to_string(), json!(mono_ms));
    }
}

fn session_state() -> &'static Mutex<SessionState> {
    SESSION.get_or_init(|| Mutex::new(new_session_state()))
}

fn trace_root(maintain: impl FnOnce(&Path)) -> PathBuf {
    storage::prepare_root(
        cfg!(test),
        std::env::var_os("CC_TRACE_DIR").map(PathBuf::from),
        crate::paths::app_runtime_local_data_dir(),
        std::env::temp_dir(),
        maintain,
    )
}

/// Delete every per-session trace folder ("Clear all history"). Cached
/// writers close first, so no open handle keeps a deleted file alive.
pub(super) fn clear_session_traces() -> std::io::Result<()> {
    with_closed_writers(|| retention::clear(&trace_root(|_| {})))
}

fn new_session_state() -> SessionState {
    let root = trace_root(retention::maintain);
    let sequence = SESSION_SEQUENCE.fetch_add(1, Ordering::SeqCst) + 1;
    let id = format!("cc-{}-{}-{sequence}", unix_ms(), std::process::id());
    SessionState {
        trace_dir: root.join(&id),
        id,
        claimed: false,
        start_recorded: false,
    }
}

fn artifact_path(path: &Path) -> String {
    let trace_dir = trace_dir();
    path.strip_prefix(&trace_dir)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn report_telemetry_failure(path: &Path, error: &std::io::Error) {
    let destination = if path
        .file_name()
        .is_some_and(|name| name == "cc-events.jsonl")
    {
        "global"
    } else {
        "session"
    };
    let message = format!(
        "[cc-telemetry] failed to append {destination} trace: {:?}",
        error.kind()
    );
    eprintln!("{message}");
    crate::debug_log::log_debug(&message);
}

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod tests;
