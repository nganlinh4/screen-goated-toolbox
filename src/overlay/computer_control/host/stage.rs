//! Windows `HostStage` adapter wrapping the DirectComposition/WebView2 stage.

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use sgt_control_core::host::HostStage;

use crate::overlay::computer_control::stage;

pub(super) struct WindowsHostStage;

impl HostStage for WindowsHostStage {
    fn draw(&self, request: &Value) -> Result<Value> {
        stage::show(request).map_err(|error| anyhow!("{error}"))
    }

    fn clear(&self, ids: &[String]) -> Result<()> {
        if ids.is_empty() || ids.iter().any(|id| id == "*") {
            stage::clear();
            return Ok(());
        }
        stage::show(&json!({ "clear": ids.join(",") })).map_err(|error| anyhow!("{error}"))?;
        Ok(())
    }

    fn active_summary(&self) -> Option<String> {
        stage::active_summary()
    }

    fn clear_marks(&self) {
        stage::clear_marks();
    }

    fn clear_all(&self) {
        stage::clear();
    }

    fn set_job(&self, label: Option<&str>) {
        stage::job(label);
    }

    fn set_watching(&self, watching: bool) {
        stage::watching(watching);
    }

    fn set_result(&self, text: &str) {
        stage::result(text);
    }

    fn show_heard(&self, text: &str) {
        stage::heard(text);
    }

    fn show_say(&self, text: &str) {
        stage::say(text);
    }

    fn hush_text(&self, after_ms: u32) {
        stage::hush(after_ms);
    }

    fn set_switches(&self, voice_on: bool, ear_on: bool) {
        stage::switches(voice_on, ear_on);
    }
}
