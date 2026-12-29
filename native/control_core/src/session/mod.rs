//! Platform-independent Dual-Core + Decision 2 Control session runtime.
//!
//! Hosts supply a [`Host`] bundle implementing transport, screen reading,
//! action execution, overlay stage, orb/audio, and runtime metadata, then run
//! [`run_session`] or spawn a background thread with [`SessionHandle::start`].

mod errand;
pub mod lifecycle;
mod lookout;
mod meaning;
mod memory;
mod mind;
pub mod project;
mod reflex;
mod requests;
mod review;
mod search;
pub mod stall;
mod talk;
mod watch;
pub mod wire;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};

use crate::ear::RATE;
use crate::host::{
    Cancel, Host, HostHands, HostLiveSocket, HostRuntime, LiveTransportError,
    live_failure_is_transient,
};
use crate::trace;
use crate::types::{ControlSummary, Screen, Stopped, View};
use talk::{Ending, Talk};

pub const DEFAULT_MAX_COMMAND_CHARS: usize = 4_000;
const RECONNECT_WAITS_MS: [u64; 5] = [0, 400, 1_200, 3_000, 6_000];

/// Sample rate (16 kHz mono PCM16 LE) expected by [`ear`](crate::ear) and Gemini Live.
pub const fn ear_rate() -> u32 {
    RATE
}

/// Parameters configuring one Control session run.
#[derive(Clone, Debug)]
pub struct SessionInputs {
    /// Send typed commands directly to the Action Core. Never inferred from mute state.
    pub text_only: bool,
    pub voice: String,
    pub voice_enabled: bool,
    pub mic_enabled: bool,
    pub max_command_chars: usize,
}

impl Default for SessionInputs {
    fn default() -> Self {
        Self {
            text_only: false,
            voice: String::new(),
            voice_enabled: true,
            mic_enabled: true,
            max_command_chars: DEFAULT_MAX_COMMAND_CHARS,
        }
    }
}

/// Snapshot metadata of the latest screen shown to the model.
#[derive(Clone, Debug)]
pub struct Shown {
    pub screen: Screen,
    pub controls: Vec<ControlSummary>,
}

impl From<&View> for Shown {
    fn from(view: &View) -> Self {
        Self {
            screen: view.screen,
            controls: view.snapshot.controls.clone(),
        }
    }
}

/// Messages delivered asynchronously into a running session loop.
#[derive(Clone, Debug)]
pub enum Note {
    MicPcm(Vec<i16>),
    Typed { goal_id: Option<u64>, text: String },
    Event(String),
    StopActing,
    Takeover(Stopped),
    SwitchVoice,
    SwitchEar,
    SetSwitches { voice_on: bool, ear_on: bool },
}

struct SessionGuard {
    cancel: Cancel,
    running: Arc<AtomicBool>,
    hands: Arc<dyn HostHands>,
    runtime: Arc<dyn HostRuntime>,
    reason: String,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.cancel.set();
        self.running.store(false, Ordering::Release);
        self.hands.retire(Stopped::Withdrawn);
        self.runtime.notify_session_ended(&self.reason);
    }
}

/// Thread handle owning a spawned Control session, usable identically on Windows and Android JNI.
pub struct SessionHandle {
    inbox: Sender<Note>,
    cancel: Cancel,
    running: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    shown: Arc<Mutex<Option<Shown>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl SessionHandle {
    /// Spawn a background session thread wired to `host`.
    pub fn start(host: Host, inputs: SessionInputs) -> Self {
        let (inbox, notes) = channel();
        let cancel = Cancel::new();
        let running = Arc::new(AtomicBool::new(true));
        let failed = Arc::new(AtomicBool::new(false));
        let shown = Arc::new(Mutex::new(None));

        let thread_cancel = cancel.clone();
        let thread_running = Arc::clone(&running);
        let thread_failed = Arc::clone(&failed);
        let thread_shown = Arc::clone(&shown);
        let hands = Arc::clone(&host.hands);
        let runtime = Arc::clone(&host.runtime);
        let handle = std::thread::spawn(move || {
            let mut guard = SessionGuard {
                cancel: thread_cancel.clone(),
                running: thread_running,
                hands,
                runtime: Arc::clone(&runtime),
                reason: "panicked".to_string(),
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                trace::session(Arc::clone(&runtime), || {
                    converse(host, inputs, notes, thread_cancel, thread_shown)
                })
            }));
            match result {
                Ok(Ok(())) => {
                    guard.reason = "ended".to_string();
                }
                Ok(Err(error)) => {
                    thread_failed.store(true, Ordering::Release);
                    let message = format!("{error:#}");
                    guard.reason = message.clone();
                    runtime.log(&format!("[Control] session ended with error: {message}"));
                    runtime.notify_user("error", &message);
                }
                Err(_) => {
                    thread_failed.store(true, Ordering::Release);
                    let message = "the session stopped unexpectedly".to_string();
                    guard.reason = "panicked".to_string();
                    runtime.log(&format!("[Control] session ended: {message}"));
                    runtime.notify_user("error", &message);
                }
            }
        });
        Self {
            inbox,
            cancel,
            running,
            failed,
            shown,
            thread: Mutex::new(Some(handle)),
        }
    }

    pub fn push_mic_pcm(&self, samples: &[i16]) {
        if !samples.is_empty() && self.is_running() {
            let _ = self.inbox.send(Note::MicPcm(samples.to_vec()));
        }
    }

    pub fn submit_goal(&self, goal_id: Option<u64>, text: String) {
        if !text.trim().is_empty() && self.is_running() {
            let _ = self.inbox.send(Note::Typed { goal_id, text });
        }
    }

    pub fn submit_text(&self, text: String) {
        self.submit_goal(None, text);
    }

    pub fn send_event(&self, event: String) {
        if !event.trim().is_empty() && self.is_running() {
            let _ = self.inbox.send(Note::Event(event));
        }
    }

    pub fn user_takeover(&self, reason: Stopped) {
        if self.is_running() {
            let _ = self.inbox.send(Note::Takeover(reason));
        }
    }

    pub fn set_switches(&self, voice_on: bool, ear_on: bool) {
        if self.is_running() {
            let _ = self.inbox.send(Note::SetSwitches { voice_on, ear_on });
        }
    }

    pub fn shown_screen(&self) -> Option<Screen> {
        self.shown
            .lock()
            .ok()
            .and_then(|s| s.as_ref().map(|v| v.screen))
    }

    pub fn shown_control(&self, id: usize) -> Option<ControlSummary> {
        self.shown
            .lock()
            .ok()
            .and_then(|s| s.as_ref()?.controls.iter().find(|c| c.id == id).cloned())
    }

    pub fn stop(&self) {
        self.cancel.set();
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    pub fn join(&self) {
        if let Ok(mut slot) = self.thread.lock()
            && let Some(thread) = slot.take()
        {
            let _ = thread.join();
        }
    }
}

impl Drop for SessionHandle {
    fn drop(&mut self) {
        self.cancel.set();
    }
}

/// Run the shared session loop synchronously until `cancel` is set or dismissed.
pub fn run_session(host: Host, inputs: SessionInputs, cancel: Cancel) -> Result<()> {
    let (_sender, notes) = channel();
    let shown = Arc::new(Mutex::new(None));
    let runtime = Arc::clone(&host.runtime);
    trace::session(runtime, || converse(host, inputs, notes, cancel, shown))
}

fn converse(
    host: Host,
    inputs: SessionInputs,
    notes: std::sync::mpsc::Receiver<Note>,
    cancel: Cancel,
    shown: Arc<Mutex<Option<Shown>>>,
) -> Result<()> {
    host.hands.note_shown(None);
    let key = host
        .runtime
        .api_key("google")
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| anyhow::Error::new(LiveTransportError::NoApiKey))?;
    if inputs.text_only {
        let silent = SessionInputs {
            voice_enabled: false,
            mic_enabled: false,
            ..inputs
        };
        let mut talk = Talk::new(host.clone(), key, &silent, shown);
        talk.run_text(&notes, &cancel);
        talk.retire(Stopped::Withdrawn);
        lifecycle::reset_stage(host.stage.as_ref(), host.orb_audio.as_ref());
        return Ok(());
    }
    if host.runtime.catalog().live_api_model.trim().is_empty() {
        bail!("live_api_model is empty in ModelCatalog");
    }
    let stage = Arc::clone(&host.stage);
    let orb = Arc::clone(&host.orb_audio);
    let mut talk = Talk::new(host.clone(), key.clone(), &inputs, shown);
    let mut result = Ok(());
    while !cancel.is_set() {
        let Some(mut live) = connect(&host, &key, &inputs.voice, &mut talk, &cancel)? else {
            break;
        };
        match talk.go_on(live.as_mut(), &notes, &cancel) {
            Ok(Ending::Stopped) => {
                live.close();
                break;
            }
            Ok(Ending::Reconnect) => {
                live.close();
            }
            Err(error) if live_failure_is_transient(&error) => {
                host.runtime
                    .log(&format!("[Control] connection lost, resuming: {error:#}"));
                live.close();
            }
            Err(error) => {
                live.close();
                result = Err(error);
                break;
            }
        }
    }
    lifecycle::reset_stage(stage.as_ref(), orb.as_ref());
    talk.retire(Stopped::Withdrawn);
    result
}

fn connect(
    host: &Host,
    key: &str,
    voice: &str,
    talk: &mut Talk,
    cancel: &Cancel,
) -> Result<Option<Box<dyn HostLiveSocket>>> {
    let url = wire::live_ws_url(key);
    let mut last_error = None;
    for wait_ms in RECONNECT_WAITS_MS {
        let mut waited = 0u64;
        while waited < wait_ms {
            if cancel.is_set() {
                return Ok(None);
            }
            let step = (wait_ms - waited).min(50);
            std::thread::sleep(Duration::from_millis(step));
            waited += step;
        }
        if cancel.is_set() {
            return Ok(None);
        }
        let setup_json =
            wire::setup(host.runtime.as_ref(), voice, talk.resume_handle()).to_string();
        let started = std::time::Instant::now();
        match host.transport.open_live_socket(&url, &setup_json, cancel) {
            Ok(socket) => {
                host.runtime.log(&format!(
                    "[Control] connected in {} ms",
                    started.elapsed().as_millis()
                ));
                return Ok(Some(socket));
            }
            Err(_) if cancel.is_set() => return Ok(None),
            Err(error) if live_failure_is_transient(&error) => {
                host.runtime
                    .log(&format!("[Control] connecting failed: {error:#}"));
                last_error = Some(error);
            }
            Err(error) if talk.forget_handle() => {
                host.runtime
                    .log(&format!("[Control] could not resume: {error:#}"));
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow!("could not connect")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{HostEyes, HostOrbAudio, HostStage, HostTransport, HttpResponse};
    use crate::types::{
        Area, Control, HostCapabilities, Job, ModelCatalog, PageText, Report, WindowSummary,
    };
    use serde_json::Value;

    struct PanicRuntime {
        ended: Mutex<Vec<String>>,
        errors: Mutex<Vec<String>>,
        caps: HostCapabilities,
        catalog: ModelCatalog,
    }

    impl HostRuntime for PanicRuntime {
        fn capabilities(&self) -> &HostCapabilities {
            &self.caps
        }
        fn catalog(&self) -> &ModelCatalog {
            &self.catalog
        }
        fn api_key(&self, _: &str) -> Option<String> {
            panic!("boom inside session runtime");
        }
        fn ui_language(&self) -> String {
            "en".to_string()
        }
        fn log(&self, _: &str) {}
        fn notify_session_ended(&self, reason: &str) {
            self.ended.lock().unwrap().push(reason.to_string());
        }
        fn notify_user(&self, level: &str, message: &str) {
            if level == "error" {
                self.errors.lock().unwrap().push(message.to_string());
            }
        }
    }

    struct TrackingHands {
        retired: Mutex<Vec<Stopped>>,
        cleared_shown: AtomicBool,
    }

    impl HostHands for TrackingHands {
        fn submit(&self, _: Job) {}
        fn next_report(&self) -> Option<Report> {
            None
        }
        fn is_busy(&self) -> bool {
            false
        }
        fn stop(&self, _: Stopped) {}
        fn retire(&self, why: Stopped) {
            self.retired.lock().unwrap().push(why);
        }
        fn begin_task(&self) {}
        fn taken_over(&self) -> Option<Stopped> {
            None
        }
        fn hold(&self, _: bool) {}
        fn note_shown(&self, view: Option<&View>) {
            if view.is_none() {
                self.cleared_shown.store(true, Ordering::SeqCst);
            }
        }
    }

    struct NoTransport;
    impl HostTransport for NoTransport {
        fn http_post_json(
            &self,
            _: &str,
            _: &[(String, String)],
            _: &str,
            _: Duration,
            _: &Cancel,
        ) -> Result<HttpResponse> {
            Err(anyhow!("unused"))
        }
        fn gemini_generate_stream(
            &self,
            _: &str,
            _: &str,
            _: &Value,
            _: Duration,
            _: &Cancel,
            _: &mut dyn FnMut(&str),
        ) -> Result<String> {
            Err(anyhow!("unused"))
        }
        fn open_live_socket(
            &self,
            _: &str,
            _: &str,
            _: &Cancel,
        ) -> Result<Box<dyn HostLiveSocket>> {
            Err(anyhow!("unused"))
        }
    }

    struct NoEyes;
    impl HostEyes for NoEyes {
        fn active_screen(&self) -> Result<Screen> {
            Err(anyhow!("unused"))
        }
        fn look(&self, _: Screen, _: Option<(i32, i32)>) -> Result<View> {
            Err(anyhow!("unused"))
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

    struct NoStage;
    impl HostStage for NoStage {
        fn draw(&self, _: &Value) -> Result<Value> {
            Ok(serde_json::json!({ "status": "done" }))
        }
        fn clear(&self, _: &[String]) -> Result<()> {
            Ok(())
        }
        fn active_summary(&self) -> Option<String> {
            None
        }
    }

    struct NoOrb;
    impl HostOrbAudio for NoOrb {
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

    #[test]
    fn session_handle_catches_panic_clears_running_retires_hands_and_notifies_end() {
        let runtime = Arc::new(PanicRuntime {
            ended: Mutex::new(Vec::new()),
            errors: Mutex::new(Vec::new()),
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
        });
        let hands = Arc::new(TrackingHands {
            retired: Mutex::new(Vec::new()),
            cleared_shown: AtomicBool::new(false),
        });
        let host = Host {
            transport: Arc::new(NoTransport),
            eyes: Arc::new(NoEyes),
            hands: Arc::clone(&hands) as _,
            stage: Arc::new(NoStage),
            orb_audio: Arc::new(NoOrb),
            runtime: Arc::clone(&runtime) as _,
        };

        let handle = SessionHandle::start(host, SessionInputs::default());
        handle.join();

        assert!(!handle.is_running());
        assert!(handle.failed());
        assert!(hands.cleared_shown.load(Ordering::SeqCst));
        assert_eq!(*hands.retired.lock().unwrap(), vec![Stopped::Withdrawn]);
        assert_eq!(*runtime.ended.lock().unwrap(), vec!["panicked".to_string()]);
        assert_eq!(runtime.errors.lock().unwrap().len(), 1);
    }
}
