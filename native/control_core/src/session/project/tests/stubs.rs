use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::host::{
    Cancel, Host, HostEyes, HostHands, HostLiveSocket, HostOrbAudio, HostRuntime, HostStage,
    HostTransport, HttpResponse,
};
use crate::types::{
    Area, Control, HostCapabilities, Job, ModelCatalog, PageText, Report, Screen, Stopped, View,
    WindowSummary,
};

struct StubTransport;
impl HostTransport for StubTransport {
    fn http_post_json(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &str,
        _: Duration,
        _: &Cancel,
    ) -> Result<HttpResponse> {
        Err(anyhow!("offline"))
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
        Err(anyhow!("offline"))
    }
    fn open_live_socket(&self, _: &str, _: &str, _: &Cancel) -> Result<Box<dyn HostLiveSocket>> {
        Err(anyhow!("offline"))
    }
}

struct StubEyes;
impl HostEyes for StubEyes {
    fn active_screen(&self) -> Result<Screen> {
        Ok(sample_screen())
    }
    fn look(&self, _: Screen, _: Option<(i32, i32)>) -> Result<View> {
        Ok(sample_view(0))
    }
    fn glance(&self, _: Screen) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn picture(&self, _: Screen, _: Option<(i32, i32)>) -> Result<Vec<u8>> {
        Ok(vec![1])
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

struct StubHands;
impl HostHands for StubHands {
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

struct StubStage;
impl HostStage for StubStage {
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

struct StubOrb;
impl HostOrbAudio for StubOrb {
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

struct StubRuntime {
    caps: HostCapabilities,
    catalog: ModelCatalog,
}
impl HostRuntime for StubRuntime {
    fn capabilities(&self) -> &HostCapabilities {
        &self.caps
    }
    fn catalog(&self) -> &ModelCatalog {
        &self.catalog
    }
    fn api_key(&self, _: &str) -> Option<String> {
        None
    }
    fn ui_language(&self) -> String {
        "en".to_string()
    }
    fn log(&self, _: &str) {}
}

pub(super) fn stub_host() -> Host {
    Host {
        transport: Arc::new(StubTransport),
        eyes: Arc::new(StubEyes),
        hands: Arc::new(StubHands),
        stage: Arc::new(StubStage),
        orb_audio: Arc::new(StubOrb),
        runtime: Arc::new(StubRuntime {
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
        }),
    }
}

pub(super) fn sample_screen() -> Screen {
    Screen {
        area: Area {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        },
        number: 1,
        count: 1,
    }
}

pub(super) fn sample_view(shade: u8) -> View {
    View {
        screen: sample_screen(),
        front_id: 1,
        front_title: "App".to_string(),
        jpeg: vec![1, 2, 3],
        notes: "Open windows: \"App\"\n".to_string(),
        glance: vec![shade; (Screen::GLANCE.0 * Screen::GLANCE.1) as usize],
        snapshot: Default::default(),
    }
}
