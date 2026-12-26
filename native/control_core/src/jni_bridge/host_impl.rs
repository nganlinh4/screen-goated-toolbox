//! JNI callback wrapper, transport/WebSocket adapter, and screen-eyes adapter.
//!
//! No Rust `Mutex` is ever held across a JNI call.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use jni::objects::{Global, JByteArray, JObject, JValue};
use jni::{JavaVM, jni_sig, jni_str};
use serde_json::{Value, json};

use super::host_ui::build_ui_adapters;
use super::protocol::{
    SessionConfig, WireHttpResponse, WireLivePoll, WireView, decode_envelope, decode_page_text,
    encode_area_box, ops, resolve_ws_socket_id,
};
use crate::host::{
    Cancel, Host, HostEyes, HostLiveSocket, HostTransport, HttpResponse, LivePoll, StreamOutcome,
};
use crate::types::{Area, Control, PageText, Screen, View, WindowSummary};

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);
static STREAM_SINKS: LazyLock<Mutex<HashMap<u64, Sender<StreamSignal>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

enum StreamSignal {
    Chunk(String),
    Done(Result<Value>),
}

pub(crate) fn deliver_stream_chunk(req_id: u64, delta: String) {
    if delta.is_empty() {
        return;
    }
    let sender = STREAM_SINKS
        .lock()
        .ok()
        .and_then(|map| map.get(&req_id).cloned());
    if let Some(tx) = sender {
        let _ = tx.send(StreamSignal::Chunk(delta));
    }
}

struct StreamSinkGuard(u64);

impl Drop for StreamSinkGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = STREAM_SINKS.lock() {
            map.remove(&self.0);
        }
    }
}

#[derive(Clone)]
pub(crate) struct JniCallback {
    vm: Arc<JavaVM>,
    obj: Arc<Global<JObject<'static>>>,
}

impl JniCallback {
    pub(crate) fn new(vm: JavaVM, obj: Global<JObject<'static>>) -> Self {
        Self {
            vm: Arc::new(vm),
            obj: Arc::new(obj),
        }
    }

    pub(crate) fn call_host(
        &self,
        op: &str,
        request: &Value,
        binary: Option<&[u8]>,
    ) -> Result<Value> {
        let req_bytes = serde_json::to_vec(request)?;
        let raw = self
            .vm
            .attach_current_thread(|env| -> jni::errors::Result<Result<Vec<u8>>> {
                let op_str = env.new_string(op)?;
                let req_arr = env.byte_array_from_slice(&req_bytes)?;
                let bin_obj: JObject<'_> = match binary {
                    Some(bytes) => env.byte_array_from_slice(bytes)?.into(),
                    None => JObject::null(),
                };
                let args = [
                    JValue::Object(op_str.as_ref()),
                    JValue::Object(req_arr.as_ref()),
                    JValue::Object(&bin_obj),
                ];
                let called = env.call_method(
                    self.obj.as_ref(),
                    jni_str!("callHost"),
                    jni_sig!("(Ljava/lang/String;[B[B)[B"),
                    &args,
                );
                match called {
                    Ok(value) => {
                        let obj = value.l()?;
                        if obj.is_null() {
                            return Ok(Err(anyhow!("callHost({op}) returned null")));
                        }
                        let byte_arr = env.cast_local::<JByteArray<'_>>(obj)?;
                        Ok(env
                            .convert_byte_array(byte_arr)
                            .map_err(|e| anyhow!("callHost({op}) bytes error: {e}")))
                    }
                    Err(err) => {
                        let msg = clear_exception(env, op, err);
                        Ok(Err(anyhow!("{msg}")))
                    }
                }
            })
            .map_err(|e| anyhow!("JNI attach/call failed for {op}: {e}"))??;
        decode_envelope(&raw).with_context(|| format!("host op {op}"))
    }

    pub(crate) fn emit_event(&self, op: &str, payload: &[u8]) {
        let _ = self
            .vm
            .attach_current_thread(|env| -> jni::errors::Result<()> {
                let op_str = env.new_string(op)?;
                let payload_arr = env.byte_array_from_slice(payload)?;
                let args = [
                    JValue::Object(op_str.as_ref()),
                    JValue::Object(payload_arr.as_ref()),
                ];
                if let Err(err) = env.call_method(
                    self.obj.as_ref(),
                    jni_str!("emitEvent"),
                    jni_sig!("(Ljava/lang/String;[B)V"),
                    &args,
                ) {
                    let _ = clear_exception(env, op, err);
                }
                Ok(())
            });
    }

    pub(crate) fn emit_json(&self, op: &str, value: &Value) {
        if let Ok(bytes) = serde_json::to_vec(value) {
            self.emit_event(op, &bytes);
        }
    }
}

fn clear_exception(env: &jni::Env<'_>, op: &str, err: jni::errors::Error) -> String {
    if env.exception_check() {
        env.exception_clear();
        return format!("Java exception in {op}: {err}");
    }
    format!("JNI error in {op}: {err}")
}

pub(crate) struct JniHostBundle {
    pub host: Host,
    pub transport: Arc<dyn HostTransport>,
    pub hands_generation: Arc<AtomicU64>,
}

pub(crate) fn build_jni_host(cb: JniCallback, cfg: SessionConfig) -> JniHostBundle {
    let ui = build_ui_adapters(cb.clone(), cfg);
    let transport: Arc<dyn HostTransport> = Arc::new(JniHostTransport { cb: cb.clone() });
    let hands_generation = ui.hands_generation;
    let host = Host {
        transport: Arc::clone(&transport),
        eyes: Arc::new(JniHostEyes { cb }),
        hands: ui.hands,
        stage: ui.stage,
        orb_audio: ui.orb_audio,
        runtime: ui.runtime,
    };
    JniHostBundle {
        host,
        transport,
        hands_generation,
    }
}

struct JniHostTransport {
    cb: JniCallback,
}

impl JniHostTransport {
    fn watch_cancel(&self, req_id: u64, cancel: &Cancel) -> Arc<AtomicBool> {
        let done = Arc::new(AtomicBool::new(false));
        let done_watch = Arc::clone(&done);
        let cancel_watch = cancel.clone();
        let cb = self.cb.clone();
        std::thread::spawn(move || {
            while !done_watch.load(Ordering::SeqCst) {
                if cancel_watch.is_set() {
                    let _ = cb.call_host(
                        ops::TRANSPORT_HTTP_CANCEL,
                        &json!({ "req_id": req_id }),
                        None,
                    );
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        });
        done
    }
}

impl HostTransport for JniHostTransport {
    fn http_post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &str,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<HttpResponse> {
        if cancel.is_set() {
            return Err(anyhow!("cancelled"));
        }
        let req_id = NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed);
        let done = self.watch_cancel(req_id, cancel);
        let req = json!({
            "req_id": req_id,
            "url": url,
            "headers": headers,
            "body": body,
            "timeout_ms": timeout.as_millis() as u64,
        });
        let result = self.cb.call_host(ops::TRANSPORT_HTTP_POST, &req, None);
        done.store(true, Ordering::SeqCst);
        Ok(serde_json::from_value::<WireHttpResponse>(result?)?.into())
    }

    fn gemini_generate_stream(
        &self,
        api_model: &str,
        api_key: &str,
        request_json: &Value,
        timeout: Duration,
        cancel: &Cancel,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<String> {
        self.gemini_generate_stream_with_outcome(
            api_model,
            api_key,
            request_json,
            timeout,
            cancel,
            on_chunk,
        )
        .result
    }

    fn gemini_generate_stream_with_outcome(
        &self,
        api_model: &str,
        api_key: &str,
        request_json: &Value,
        timeout: Duration,
        cancel: &Cancel,
        on_chunk: &mut dyn FnMut(&str),
    ) -> StreamOutcome {
        if cancel.is_set() {
            return StreamOutcome {
                result: Err(anyhow!("cancelled")),
                saw_transient_retry: false,
            };
        }
        let req_id = NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel::<StreamSignal>();
        if let Ok(mut map) = STREAM_SINKS.lock() {
            map.insert(req_id, tx.clone());
        }
        let _sink_guard = StreamSinkGuard(req_id);
        let done = self.watch_cancel(req_id, cancel);
        let req = json!({
            "req_id": req_id,
            "api_model": api_model,
            "api_key": api_key,
            "request_json": request_json,
            "timeout_ms": timeout.as_millis() as u64,
        });
        let cb = self.cb.clone();
        let done_worker = Arc::clone(&done);
        let worker = std::thread::spawn(move || {
            let result = cb.call_host(ops::TRANSPORT_GEMINI_STREAM, &req, None);
            done_worker.store(true, Ordering::SeqCst);
            let _ = tx.send(StreamSignal::Done(result));
        });
        let mut streamed_any = false;
        let final_result = loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(StreamSignal::Chunk(delta)) => {
                    streamed_any = true;
                    on_chunk(&delta);
                }
                Ok(StreamSignal::Done(res)) => break res,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    break Err(anyhow!("gemini_stream worker disconnected"));
                }
            }
        };
        done.store(true, Ordering::SeqCst);
        let _ = worker.join();
        while let Ok(StreamSignal::Chunk(delta)) = rx.try_recv() {
            streamed_any = true;
            on_chunk(&delta);
        }
        match final_result {
            Ok(val) => {
                let saw_retry = val
                    .get("saw_transient_retry")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let result = val
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("gemini_stream missing text"))
                    .map(|s| {
                        if !streamed_any && !s.is_empty() {
                            on_chunk(s);
                        }
                        s.to_string()
                    });
                StreamOutcome {
                    result,
                    saw_transient_retry: saw_retry,
                }
            }
            Err(err) => StreamOutcome {
                result: Err(err),
                saw_transient_retry: false,
            },
        }
    }

    fn open_live_socket(
        &self,
        url: &str,
        setup_json: &str,
        cancel: &Cancel,
    ) -> Result<Box<dyn HostLiveSocket>> {
        if cancel.is_set() {
            return Err(anyhow!("cancelled"));
        }
        let requested_socket_id = NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed);
        let resp = self.cb.call_host(
            ops::TRANSPORT_WS_OPEN,
            &json!({ "socket_id": requested_socket_id, "url": url, "setup_json": setup_json }),
            None,
        )?;
        let socket_id = resolve_ws_socket_id(&resp, requested_socket_id);
        Ok(Box::new(JniLiveSocket {
            cb: self.cb.clone(),
            socket_id,
            closed: false,
        }))
    }
}

struct JniLiveSocket {
    cb: JniCallback,
    socket_id: u64,
    closed: bool,
}

impl HostLiveSocket for JniLiveSocket {
    fn send_text(&mut self, json_text: &str) -> Result<()> {
        self.cb.call_host(
            ops::TRANSPORT_WS_SEND,
            &json!({ "socket_id": self.socket_id, "text": json_text }),
            None,
        )?;
        Ok(())
    }

    fn poll(&mut self, timeout: Duration) -> Result<LivePoll> {
        let val = self.cb.call_host(
            ops::TRANSPORT_WS_POLL,
            &json!({ "socket_id": self.socket_id, "timeout_ms": timeout.as_millis() as u64 }),
            None,
        )?;
        serde_json::from_value::<WireLivePoll>(val)?.into_live_poll()
    }

    fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            let _ = self.cb.call_host(
                ops::TRANSPORT_WS_CLOSE,
                &json!({ "socket_id": self.socket_id }),
                None,
            );
        }
    }
}

impl Drop for JniLiveSocket {
    fn drop(&mut self) {
        self.close();
    }
}

struct JniHostEyes {
    cb: JniCallback,
}

impl HostEyes for JniHostEyes {
    fn active_screen(&self) -> Result<Screen> {
        Ok(serde_json::from_value(self.cb.call_host(
            ops::EYES_SCREEN_IN_USE,
            &json!({}),
            None,
        )?)?)
    }

    fn look(&self, screen: Screen, pointer_px: Option<(i32, i32)>) -> Result<View> {
        let val = self.cb.call_host(
            ops::EYES_LOOK,
            &json!({ "screen": screen, "pointer_px": pointer_px }),
            None,
        )?;
        serde_json::from_value::<WireView>(val)?.into_view()
    }

    fn glance(&self, screen: Screen) -> Result<Vec<u8>> {
        let val = self
            .cb
            .call_host(ops::EYES_GLANCE, &json!({ "screen": screen }), None)?;
        let b64 = val
            .get("bytes_b64")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("eyes.glance missing bytes_b64"))?;
        Ok(STANDARD.decode(b64)?)
    }

    fn picture(&self, screen: Screen, pointer_px: Option<(i32, i32)>) -> Result<Vec<u8>> {
        let val = self.cb.call_host(
            ops::EYES_PICTURE,
            &json!({ "screen": screen, "pointer_px": pointer_px }),
            None,
        )?;
        let b64 = val
            .get("jpeg_b64")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("eyes.picture missing jpeg_b64"))?;
        Ok(STANDARD.decode(b64)?)
    }

    fn close_up(&self, screen: Screen, place: (i32, i32)) -> Result<(Area, Vec<u8>)> {
        let area = screen.piece_around(place, (420, 320));
        let jpeg = self.crop_picture(screen, encode_area_box(screen, area))?;
        Ok((area, jpeg))
    }

    fn crop_picture(&self, screen: Screen, box_norm: [f64; 4]) -> Result<Vec<u8>> {
        let val = self.cb.call_host(
            ops::EYES_ZOOM,
            &json!({ "screen": screen, "box_norm": box_norm }),
            None,
        )?;
        let b64 = val
            .get("jpeg_b64")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("eyes.zoom missing jpeg_b64"))?;
        Ok(STANDARD.decode(b64)?)
    }

    fn page_text(&self, _cancel: &Cancel) -> Option<PageText> {
        let val = self
            .cb
            .call_host(ops::EYES_PAGE_TEXT, &json!({}), None)
            .ok()?;
        decode_page_text(val).ok().flatten()
    }

    fn front_window(&self) -> Option<WindowSummary> {
        self.open_windows().into_iter().find(|w| w.in_front)
    }

    fn open_windows(&self) -> Vec<WindowSummary> {
        Vec::new()
    }

    fn controls(&self, screen: Screen) -> Vec<Control> {
        self.cb
            .call_host(ops::EYES_FIND_TARGETS, &json!({ "screen": screen }), None)
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deliver_stream_chunk_forwards_non_empty_deltas_and_cleans_up() {
        let req_id = 999_001;
        let (tx, rx) = mpsc::channel();
        STREAM_SINKS.lock().unwrap().insert(req_id, tx);
        let guard = StreamSinkGuard(req_id);
        deliver_stream_chunk(req_id, String::new());
        deliver_stream_chunk(req_id, "hel".into());
        deliver_stream_chunk(req_id, "lo".into());
        let first = rx.try_recv().unwrap();
        let second = rx.try_recv().unwrap();
        assert!(matches!(first, StreamSignal::Chunk(s) if s == "hel"));
        assert!(matches!(second, StreamSignal::Chunk(s) if s == "lo"));
        drop(guard);
        assert!(!STREAM_SINKS.lock().unwrap().contains_key(&req_id));
    }
}
