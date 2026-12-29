//! Windows `HostRuntime` adapter wiring config, catalog, credentials, logging,
//! diagnostic capture, and user notifications into `sgt_control_core`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, anyhow, bail};
use chrono::Local;
use serde_json::Value;
use sgt_control_core::host::{HostRuntime, HostTransport};
use sgt_control_core::judge::Judge;
use sgt_control_core::types::{HostCapabilities, ModelCatalog, ModelSpec};

use super::capture;
use super::transport::WindowsHostTransport;
use crate::model_config::{
    CONTROL_LIVE_API_MODEL, CONTROL_PAINTING_MODEL_CHAIN_IDS, CONTROL_STUCK_MODEL_CHAIN_IDS,
    CONTROL_THINKING_MODEL_CHAIN_IDS, CONTROL_WORKING_MODEL_CHAIN_IDS, get_model_by_id,
};
use crate::overlay::computer_control::{grounder, hands, notice, stage};
use crate::win_raii::lock_unpoisoned;

const DECISION_MODEL: &str = "gemini-decision-2";
const GROQ_SEARCH_API_MODEL: &str = "openai/gpt-oss-120b";
const GEMINI_SEARCH_API_MODEL: &str = "gemini-robotics-er-2-preview";

pub(in crate::overlay::computer_control) struct WindowsHostRuntime {
    gui_only: bool,
    capabilities: HostCapabilities,
    catalog: ModelCatalog,
}

impl WindowsHostRuntime {
    pub(in crate::overlay::computer_control) fn new() -> Self {
        Self::for_session(false)
    }

    pub(super) fn for_session(gui_only: bool) -> Self {
        Self {
            gui_only,
            capabilities: windows_capabilities(),
            catalog: windows_catalog(),
        }
    }

    pub(super) fn google_api_key_or_empty(&self) -> String {
        self.api_key("google").unwrap_or_default()
    }

    pub(super) fn catalog_snapshot(&self) -> ModelCatalog {
        self.catalog.clone()
    }
}

pub(in crate::overlay::computer_control) fn read_config<T>(
    read: impl FnOnce(&crate::config::Config) -> T,
) -> T {
    read(&lock_unpoisoned(&crate::APP).config)
}

pub(in crate::overlay::computer_control) fn google_api_key() -> Result<String> {
    let configured = read_config(|config| config.gemini_api_key.clone());
    let key = crate::api::provider_credentials::resolve("GEMINI_API_KEY", &configured);
    if key.is_empty() {
        bail!(crate::api::gemini_live::setup_failure::NO_API_KEY);
    }
    Ok(key)
}

pub(in crate::overlay::computer_control) fn transport_and_judge()
-> Option<(Arc<dyn HostTransport>, Judge)> {
    let key = google_api_key().ok()?;
    let transport: Arc<dyn HostTransport> = Arc::new(WindowsHostTransport);
    let judge = Judge::new(key, Arc::clone(&transport)).with_model(DECISION_MODEL);
    Some((transport, judge))
}

pub(super) fn windows_capabilities() -> HostCapabilities {
    let user_folders = hands::files::folders()
        .into_iter()
        .map(|(name, path)| (name.to_string(), path.display().to_string()))
        .collect();
    HostCapabilities {
        platform: "windows".to_string(),
        has_shell: true,
        shell_label: "Windows PowerShell 5.1".to_string(),
        has_multi_window: true,
        has_media_transport: true,
        has_overlay: true,
        system_prompt_host_notes: "On Windows, the Action Core can execute persistent Windows \
            PowerShell 5.1 scripts alongside native Win32/UIA inspection, window management, \
            media transport control, mouse/keyboard input, and screen overlays."
            .to_string(),
        program_tool_notes: "- A program is PowerShell 5.1 and runs at once in one open session with the rights of the user. Variables and functions stay for the next program. All of .NET Framework, COM, WMI, the registry, WinRT and Win32 (Add-Type with DllImport) is there. $Desktop, $Documents, $Downloads, $Pictures, $Music and $Videos are the real folders of the user; those below $HOME are often other ones. Write / in paths, because \\ gets lost on the way.\n\
- These native functions of the app are there too. Things that they return can be piped into the others. All places are physical screen pixels.\n\
  - Get-Window [-Title t] [-Program p] [-InFront]: open windows, front first: Handle, Title, Program, InFront, Minimized, Maximized, Left, Top, Width, Height.\n\
  - Set-Window -Window w [-State focus|maximize|minimize|restore|close] [-Place left|right|top|bottom|\"top left\"|..|full] or [-Left] [-Top] [-Width] [-Height]: change windows. -Place gives that half or quarter of the screen. close lets the program ask about unsaved work, which ending its process would lose.\n\
  - Get-Screen [-Number n]: the monitor in use or number n: Number, Count, Left, Top, Width, Height, and WorkLeft, WorkTop, WorkWidth, WorkHeight without the taskbar.\n\
  - Get-Control [-Window w] [-Kind k] [-Name t] [-InView]: what a window reports, all of it or only what is in view, in reading order: Id, Name, Kind, Value, State, Left, Top, Width, Height, InView, Window. Kinds: button, link, edit, text, picture, checkbox, radio, tab, list item, menu item, tree item, combobox, row, cell, heading and others; a wrong one names them all.\n\
  - Invoke-Control -Control c [-Action press|select|toggle|expand|collapse|reveal|focus] [-Text t]: use controls without the mouse, also behind other windows. reveal scrolls to it. -Text fills a field. Returns their new state.\n\
  - Get-PageText [-Window w]: all words of a page or document.\n\
  - Save-Capture -Of things [-Path file or folder]: a sharp picture of each window, control, screen or place, also of a covered window. Returns the paths. You see the pictures with the report. For everything that the user has on the screen: an address that a program fetches lacks the sign-in of the user and may give something else.\n\
  - Copy-Picture -Of thing: puts a picture of it on the clipboard.\n\
  - Show-Picture -Path files [-Caption texts]: puts pictures side by side before the user.\n\
  - Show-Mark -Of things [-Kind ring|box|highlight|underline|arrow|cross|dot|spotlight] [-Text t] [-Color c]: marks each of them at its exact place, for the user.\n\
  - Show-Note -Text t: puts a text or a table before the user.\n\
  - Add-View -Path files: shows picture files to you with the report.\n\
  - Send-Keys [-Keys 'ctrl+c'] [-Text t], Send-Pointer -X x -Y y [-Action click|double|right|middle|move]: real input into what is in front. Only when nothing else reaches it.\n\
- -Title, -Program and -Name take a part of the name, or a pattern with * and ?. When you know a thing only from the picture or the screen notes, find it by its name there, or give its place as [pscustomobject]@{Name=..;Left=..;Top=..;Width=..;Height=..}.\n\
- Do all that the goal needs in one program. When you first have to find something out, write a program that only looks.\n\
- Its output is all that you get back, so print the facts that answer the user or prove the effect, read again after the change. Never print that something worked without having checked it.\n\
- Do only what the goal covers. Never replace, overwrite, end or delete what the user did not name for that; take a new name instead. The ending of a file must be what the file really is.\n\
- When a program fails, its report says where. Mend that cause or take another way; do not run the same again."
            .to_string(),
        program_vet_notes: "This PowerShell program is about to run on the computer of the user. \
            Get-Control finds pictures, buttons and texts on the screen, Save-Capture takes a picture of \
            one and returns the path of the new file, Copy-Picture puts one on the clipboard, Show-Mark \
            draws marks around things, Show-Picture and Show-Note put something before the user, \
            Set-Window places or closes windows, Remove-Item moves files to the recycle bin:"
            .to_string(),
        user_folders,
    }
}

pub(super) fn windows_catalog() -> ModelCatalog {
    let live_max_output_tokens = crate::model_config::live_endpoint_profile(CONTROL_LIVE_API_MODEL)
        .and_then(|profile| profile.max_output_tokens);
    ModelCatalog {
        live_api_model: CONTROL_LIVE_API_MODEL.to_string(),
        live_max_output_tokens,
        working: specs_for(CONTROL_WORKING_MODEL_CHAIN_IDS),
        stuck: specs_for(CONTROL_STUCK_MODEL_CHAIN_IDS),
        thinking: specs_for(CONTROL_THINKING_MODEL_CHAIN_IDS),
        painting: specs_for(CONTROL_PAINTING_MODEL_CHAIN_IDS),
        decision_model: DECISION_MODEL.to_string(),
        groq_search_model: Some(GROQ_SEARCH_API_MODEL.to_string()),
        gemini_search_model: GEMINI_SEARCH_API_MODEL.to_string(),
    }
}

fn specs_for(ids: &[&str]) -> Vec<ModelSpec> {
    ids.iter()
        .filter_map(|id| {
            let model = get_model_by_id(id)?;
            Some(ModelSpec {
                id: model.id,
                api_name: model.full_name,
                provider: model.provider,
            })
        })
        .collect()
}

pub(super) fn text_diagnostics_enabled() -> bool {
    allow_text(
        cfg!(debug_assertions),
        crate::paths::runtime_state_root().is_some(),
        std::env::var("SGT_CONTROL_TEXT_DIAGNOSTICS")
            .ok()
            .as_deref(),
    )
}

fn allow_text(debug: bool, isolated: bool, setting: Option<&str>) -> bool {
    debug && isolated && setting == Some("1")
}

pub(super) fn begin_capture_session() -> Option<capture::Guard> {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let enabled = text_diagnostics_enabled();
    capture::begin_session(enabled, NEXT.fetch_add(1, Ordering::Relaxed)).map(|(_, guard)| guard)
}

impl HostRuntime for WindowsHostRuntime {
    fn gui_only(&self) -> bool {
        self.gui_only
    }

    fn capabilities(&self) -> &HostCapabilities {
        &self.capabilities
    }

    fn catalog(&self) -> &ModelCatalog {
        &self.catalog
    }

    fn api_key(&self, provider: &str) -> Option<String> {
        let key = match provider {
            "google" | "gemini" | "gemini-live" => {
                let configured = read_config(|config| config.gemini_api_key.clone());
                crate::api::provider_credentials::resolve("GEMINI_API_KEY", &configured)
            }
            "groq" => {
                let configured = read_config(|config| config.api_key.clone());
                crate::api::provider_credentials::resolve("GROQ_API_KEY", &configured)
            }
            _ => String::new(),
        };
        (!key.trim().is_empty()).then_some(key)
    }

    fn ui_language(&self) -> String {
        if cfg!(test) {
            "en".to_string()
        } else {
            crate::user_failure::ui_language()
        }
    }

    fn log(&self, line: &str) {
        crate::log_info!("{line}");
    }

    fn verbose_logging(&self) -> bool {
        cfg!(debug_assertions) || std::env::var_os("SGT_CONTROL_LOG").is_some()
    }

    fn text_diagnostics_enabled(&self) -> bool {
        text_diagnostics_enabled()
    }

    fn now_hhmmss(&self) -> String {
        Local::now().format("%H:%M:%S").to_string()
    }

    fn now_date_label(&self) -> String {
        Local::now().format("%A, %B %-d, %Y, %H:%M").to_string()
    }

    fn setup_notice(&self) -> Option<String> {
        grounder::setup::now().map(|setup| setup.told().to_string())
    }

    fn emit_capture_json(
        &self,
        turn: usize,
        elapsed_ms: u64,
        batch: usize,
        kind: &str,
        payload: &Value,
    ) {
        capture::record_json(turn, elapsed_ms, batch, kind, payload);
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
        capture::record_frame(turn, elapsed_ms, batch, source, jpeg, notes);
    }

    fn notify_task_finished(&self, goal_id: Option<u64>, status: &str, summary: &str) {
        if let Some(id) = goal_id {
            stage::finish_command(id, status, summary);
        }
    }

    fn notify_user(&self, level: &str, message: &str) {
        if level == "error" {
            notice::session_failed(&anyhow!("{message}"));
        } else {
            crate::log_info!("[Control] {level}: {message}");
        }
    }

    fn claim_model_attempt(&self, model_id: &str) -> Result<(), String> {
        match crate::retry_model_chain::claim_model_attempt(model_id) {
            None => Ok(()),
            Some(reason) => Err(reason),
        }
    }

    fn record_model_success(&self, model_id: &str) {
        crate::retry_model_chain::record_model_success(model_id);
    }

    fn record_chain_failure(&self, model_id: &str, failure: sgt_control_core::ChainFailure) {
        crate::retry_model_chain::record_chain_failure(
            model_id,
            &crate::retry_model_chain::ChainFailure::of_text(failure.text()),
        );
    }

    fn release_model_probe(&self, model_id: &str) {
        crate::retry_model_chain::release_model_probe(model_id);
    }

    fn is_model_resting(&self, model_id: &str) -> bool {
        crate::retry_model_chain::is_model_resting(model_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_config::ModelType;

    #[test]
    fn every_thinker_can_see() {
        let catalog = windows_catalog();
        for spec in catalog
            .working
            .iter()
            .chain(&catalog.stuck)
            .chain(&catalog.thinking)
        {
            let model = get_model_by_id(&spec.id).unwrap();
            assert_eq!(model.provider, "google", "{}", spec.id);
            assert_eq!(model.model_type, ModelType::Vision, "{}", spec.id);
        }
    }

    #[test]
    fn windows_catalog_resolves_vision_and_painting_models() {
        let catalog = windows_catalog();
        assert!(!catalog.live_api_model.is_empty());
        assert!(!catalog.working.is_empty());
        assert!(!catalog.stuck.is_empty());
        assert!(!catalog.painting.is_empty());
        for spec in catalog
            .working
            .iter()
            .chain(&catalog.stuck)
            .chain(&catalog.thinking)
        {
            let model = get_model_by_id(&spec.id).unwrap();
            assert_eq!(model.provider, "google", "{}", spec.id);
            assert_eq!(model.model_type, ModelType::Vision, "{}", spec.id);
        }
        for spec in &catalog.painting {
            let model = get_model_by_id(&spec.id).unwrap();
            assert_eq!(model.provider, "google", "{}", spec.id);
        }
    }

    #[test]
    fn text_diagnostics_require_debug_isolated_state_and_opt_in() {
        assert!(allow_text(true, true, Some("1")));
        assert!(!allow_text(true, false, Some("1")));
        assert!(!allow_text(false, true, Some("1")));
        assert!(!allow_text(true, true, Some("0")));
        assert!(!allow_text(true, true, None));
    }

    #[test]
    fn only_names_and_states_of_our_own_reach_the_log() {
        for name in ["act", "keep_scrolling", "recall_history", "do", "show"] {
            assert_eq!(sgt_control_core::trace::tool_name(name), name);
        }
        assert_eq!(sgt_control_core::trace::tool_name("made up"), "unknown");
        assert_eq!(
            sgt_control_core::trace::status(&serde_json::json!({"status": "done"})),
            "done"
        );
        assert_eq!(
            sgt_control_core::trace::status(&serde_json::json!({"status": "made up"})),
            "unknown"
        );
    }
}
