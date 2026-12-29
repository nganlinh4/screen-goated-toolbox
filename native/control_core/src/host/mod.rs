//! Cross-platform traits implemented by desktop (Windows) and Android hosts.

mod live_error;
mod live_frame;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::retry::ChainFailure;
use crate::types::{
    Area, Control, HostCapabilities, Job, ModelCatalog, PageText, Report, Screen, Stopped, View,
    WindowSummary,
};

pub use live_error::{LiveTransportError, live_failure_is_transient, live_report_is_transient};
pub use live_frame::{
    LiveFunctionCall, LiveGoAway, LiveServerFrame, LiveSessionResumption, LiveTextPart,
    parse_server_frame,
};

/// Cooperative hierarchical cancellation flag shared across requests and racing workers.
#[derive(Clone, Debug)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    parent: Option<Box<Cancel>>,
}

impl Default for Cancel {
    fn default() -> Self {
        Self::new()
    }
}

impl Cancel {
    pub fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            parent: None,
        }
    }

    pub fn from_atomic(flag: Arc<AtomicBool>) -> Self {
        Self { flag, parent: None }
    }

    pub fn as_atomic(&self) -> &Arc<AtomicBool> {
        &self.flag
    }

    pub fn is_set(&self) -> bool {
        self.flag.load(Ordering::SeqCst) || self.parent.as_ref().is_some_and(|p| p.is_set())
    }

    pub fn set(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn clear(&self) {
        self.flag.store(false, Ordering::SeqCst);
    }

    /// Derive a child token cancelled when either this parent or the child itself is set.
    pub fn child(&self) -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            parent: Some(Box::new(self.clone())),
        }
    }
}

/// Minimal HTTP JSON response returned by [`HostTransport::http_post_json`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

impl HttpResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json<T: DeserializeOwned>(&self) -> Result<T> {
        Ok(serde_json::from_str(&self.body)?)
    }
}

/// Result of one non-fatal poll against a [`HostLiveSocket`].
#[derive(Clone, Debug, PartialEq)]
pub enum LivePoll {
    Frame(Box<LiveServerFrame>),
    Closed { code: Option<u16>, reason: String },
    Timeout,
}

/// Bidirectional WebSocket transport for a Gemini Live session.
pub trait HostLiveSocket: Send {
    fn send_text(&mut self, json: &str) -> Result<()>;
    fn poll(&mut self, timeout: Duration) -> Result<LivePoll>;
    fn close(&mut self);
}

/// Outcome of a streaming Gemini `generateContent` call, including whether the
/// transport saw any transient provider retry before returning or cancelling.
#[derive(Debug)]
pub struct StreamOutcome {
    pub result: Result<String>,
    pub saw_transient_retry: bool,
}

/// Network transport implemented by each platform (e.g. `ureq`/`tungstenite` on PC, OkHttp on Android).
pub trait HostTransport: Send + Sync {
    fn http_post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &str,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<HttpResponse>;

    /// Stream text deltas from a Gemini `generateContent` endpoint and return the concatenated output.
    fn gemini_generate_stream(
        &self,
        api_model: &str,
        api_key: &str,
        request_json: &Value,
        timeout: Duration,
        cancel: &Cancel,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<String>;

    /// Like [`Self::gemini_generate_stream`], also reporting whether any transient retry occurred.
    fn gemini_generate_stream_with_outcome(
        &self,
        api_model: &str,
        api_key: &str,
        request_json: &Value,
        timeout: Duration,
        cancel: &Cancel,
        on_chunk: &mut dyn FnMut(&str),
    ) -> StreamOutcome {
        StreamOutcome {
            result: self.gemini_generate_stream(
                api_model,
                api_key,
                request_json,
                timeout,
                cancel,
                on_chunk,
            ),
            saw_transient_retry: false,
        }
    }

    fn open_live_socket(
        &self,
        url: &str,
        setup_json: &str,
        cancel: &Cancel,
    ) -> Result<Box<dyn HostLiveSocket>>;
}

/// Platform screen capture, accessibility tree inspection, and optional local grounding.
pub trait HostEyes: Send + Sync {
    fn active_screen(&self) -> Result<Screen>;
    fn look(&self, screen: Screen, pointer_px: Option<(i32, i32)>) -> Result<View>;
    fn glance(&self, screen: Screen) -> Result<Vec<u8>>;
    fn picture(&self, screen: Screen, pointer_px: Option<(i32, i32)>) -> Result<Vec<u8>>;
    /// Capture an enlarged crop around `place` in physical screen pixels.
    fn close_up(&self, screen: Screen, place: (i32, i32)) -> Result<(Area, Vec<u8>)>;
    /// Capture a cropped JPEG for an arbitrary `0..=1000` screen box `[left, top, right, bottom]`.
    fn crop_picture(&self, screen: Screen, box_norm: [f64; 4]) -> Result<Vec<u8>>;
    fn page_text(&self, cancel: &Cancel) -> Option<PageText>;
    fn front_window(&self) -> Option<WindowSummary>;
    fn open_windows(&self) -> Vec<WindowSummary>;
    fn controls(&self, screen: Screen) -> Vec<Control>;
    fn front_url(&self) -> Option<String>;
    fn cursor_pos(&self) -> Option<(i32, i32)>;
    fn media_summary(&self) -> Option<String>;
}

/// Platform action executor and interrupt surface.
pub trait HostHands: Send + Sync {
    fn submit(&self, job: Job);
    fn next_report(&self) -> Option<Report>;
    fn is_busy(&self) -> bool;
    fn stop(&self, why: Stopped);
    fn retire(&self, why: Stopped);
    fn begin_task(&self);
    fn taken_over(&self) -> Option<Stopped>;
    fn hold(&self, held: bool);
    fn batch_progress(&self) -> Option<String> {
        None
    }
    /// Record the exact screen view the planner last decided on so host-side
    /// target resolution and zoomed crops match what the model saw.
    fn note_shown(&self, _view: Option<&View>) {}
}

/// Platform overlay/annotation stage.
pub trait HostStage: Send + Sync {
    fn draw(&self, request: &Value) -> Result<Value>;
    fn clear(&self, ids: &[String]) -> Result<()>;
    fn active_summary(&self) -> Option<String>;
    fn clear_marks(&self) {}
    fn clear_all(&self) {}
    fn set_job(&self, _label: Option<&str>) {}
    fn set_watching(&self, _watching: bool) {}
    fn set_result(&self, _text: &str) {}
    fn show_heard(&self, _text: &str) {}
    fn show_say(&self, _text: &str) {}
    fn hush_text(&self, _after_ms: u32) {}
    fn set_switches(&self, _voice_on: bool, _ear_on: bool) {}
}

/// Platform orb status indicator, speaker playback, and microphone capture.
pub trait HostOrbAudio: Send + Sync {
    fn set_orb_state(&self, state: &str, caption: Option<&str>);
    fn play_pcm(&self, pcm16: &[i16], sample_rate: u32);
    fn stop_playback(&self);
    fn playback_loudness(&self) -> Option<f64>;
    fn take_mic_pcm(&self) -> Vec<i16>;
    fn set_mic_enabled(&self, enabled: bool);
    fn set_sound_level(&self, _level: f32) {}
    fn finish_speech(&self) {}
    fn pause_speech(&self, _paused: bool) {}
    fn is_speaking(&self) -> bool {
        self.playback_loudness().is_some()
    }
    fn restore_home(&self) {}
}

/// Platform runtime metadata, credentials, logging, and diagnostic event sinks.
pub trait HostRuntime: Send + Sync {
    /// Limit this session to observing and interacting with the GUI.
    fn gui_only(&self) -> bool {
        false
    }
    fn capabilities(&self) -> &HostCapabilities;
    fn catalog(&self) -> &ModelCatalog;
    fn api_key(&self, provider: &str) -> Option<String>;
    fn ui_language(&self) -> String;
    fn log(&self, line: &str);
    fn verbose_logging(&self) -> bool {
        false
    }
    fn text_diagnostics_enabled(&self) -> bool {
        false
    }
    fn now_hhmmss(&self) -> String {
        utc_hhmmss()
    }
    fn now_date_label(&self) -> String {
        utc_date_label()
    }
    fn setup_notice(&self) -> Option<String> {
        None
    }
    fn notify_session_ended(&self, _reason: &str) {}
    fn notify_task_finished(&self, _goal_id: Option<u64>, _status: &str, _summary: &str) {}
    fn emit_capture_json(
        &self,
        _turn: usize,
        _elapsed_ms: u64,
        _batch: usize,
        _kind: &str,
        _payload: &Value,
    ) {
    }
    fn emit_capture_frame(
        &self,
        _turn: usize,
        _elapsed_ms: u64,
        _batch: usize,
        _source: &str,
        _jpeg: &[u8],
        _notes: Option<&str>,
    ) {
    }
    fn notify_user(&self, _level: &str, _message: &str) {}

    fn claim_model_attempt(&self, model_id: &str) -> Result<(), String> {
        match crate::retry::claim_model_attempt(model_id) {
            None => Ok(()),
            Some(reason) => Err(reason),
        }
    }
    fn record_model_success(&self, model_id: &str) {
        crate::retry::record_model_success(model_id);
    }
    fn record_chain_failure(&self, model_id: &str, failure: ChainFailure) {
        crate::retry::record_chain_failure(model_id, &failure);
    }
    fn release_model_probe(&self, model_id: &str) {
        crate::retry::release_model_probe(model_id);
    }
    fn is_model_resting(&self, model_id: &str) -> bool {
        crate::retry::is_model_resting(model_id)
    }
}

fn utc_datetime() -> (i64, u32, u32, u64, u64, u64) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let hour = tod / 3_600;
    let min = (tod % 3_600) / 60;
    let sec = tod % 60;
    // Civil date from Unix days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = y + i64::from(month <= 2);
    (year, month, day, hour, min, sec)
}

fn utc_hhmmss() -> String {
    let (_, _, _, h, m, s) = utc_datetime();
    format!("{h:02}:{m:02}:{s:02}")
}

fn utc_date_label() -> String {
    let (y, mo, d, h, m, _) = utc_datetime();
    format!("{y:04}-{mo:02}-{d:02}, {h:02}:{m:02} UTC")
}

/// Bundle of all platform adapters handed to the shared Control core.
#[derive(Clone)]
pub struct Host {
    pub transport: Arc<dyn HostTransport>,
    pub eyes: Arc<dyn HostEyes>,
    pub hands: Arc<dyn HostHands>,
    pub stage: Arc<dyn HostStage>,
    pub orb_audio: Arc<dyn HostOrbAudio>,
    pub runtime: Arc<dyn HostRuntime>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_cancel_inherits_parent_without_cancelling_parent() {
        let parent = Cancel::new();
        let child = parent.child();
        assert!(!parent.is_set() && !child.is_set());

        child.set();
        assert!(child.is_set());
        assert!(!parent.is_set());

        let child2 = parent.child();
        parent.set();
        assert!(parent.is_set() && child2.is_set());
    }

    #[test]
    fn http_response_checks_status_and_parses_json() {
        let ok = HttpResponse {
            status: 200,
            body: r#"{"ok":true}"#.to_string(),
        };
        assert!(ok.is_success());
        assert_eq!(ok.json::<Value>().unwrap()["ok"], true);
        let err = HttpResponse {
            status: 503,
            body: "busy".to_string(),
        };
        assert!(!err.is_success());
    }
}
