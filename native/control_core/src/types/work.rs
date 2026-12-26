//! Work items, execution results, target provenance, capabilities, and model catalogs.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::steps::{Batch, Plan};
use crate::types::{Area, Passage, Picture, View};

/// Immediate user or session interruption that halts execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stopped {
    EscapePressed,
    MouseMoved,
    PressedStop,
    UserSpoke,
    /// The model or the session withdrew the request.
    Withdrawn,
}

impl Stopped {
    pub fn reason(self) -> &'static str {
        match self {
            Self::EscapePressed => "the user pressed Escape to stop you",
            Self::MouseMoved => "the user took the mouse",
            Self::PressedStop => "the user pressed stop",
            Self::UserSpoke => "the user started speaking",
            Self::Withdrawn => "the request was withdrawn",
        }
    }
}

/// Why a step or job did not finish.
#[derive(Debug)]
pub enum Trouble {
    Stopped(Stopped),
    /// Stable diagnostic code and explanation for the model.
    Problem(&'static str, String),
}

impl Trouble {
    /// Nothing was done because the intended target was absent.
    pub fn is_absence(&self) -> bool {
        matches!(
            self,
            Self::Problem("target_missing" | "target_timeout" | "words_not_found", _)
        )
    }
}

impl From<Stopped> for Trouble {
    fn from(why: Stopped) -> Self {
        Self::Stopped(why)
    }
}

impl From<anyhow::Error> for Trouble {
    fn from(error: anyhow::Error) -> Self {
        Self::Problem("operation_error", format!("{error:#}"))
    }
}

/// Outcome of running all steps in a single request.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub body: Value,
    pub pointer_mark: Option<(i32, i32)>,
    pub motion_frames: Vec<Picture>,
}

/// Grounded metadata about the exact target an executed step resolved to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedTargetInfo {
    pub name: String,
    pub kind: String,
    pub owner: Option<String>,
    pub mark: Option<String>,
    pub href: Option<String>,
    pub area: Option<Area>,
    /// Resolution path used (`id`, `name`, `ocr`, `closeup`, `point`, `grounder`, etc.).
    pub method: String,
    /// Normalized `0..=1000` model coordinate when known.
    pub model_point: Option<(f32, f32)>,
}

/// Record of a previously tried target that led to an undesired state/destination,
/// preventing retries from blindly re-selecting the same control.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RejectedTarget {
    pub from_url: Option<String>,
    pub resolved_name: String,
    pub resolved_kind: String,
    pub owner: Option<String>,
    pub mark: Option<String>,
    pub area: Option<Area>,
    pub model_point: Option<(f32, f32)>,
    pub dest_url: Option<String>,
    pub reason: String,
}

/// Per-step execution summary suitable for structured diagnostics and reports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StepResult {
    pub index: usize,
    pub action: String,
    pub target: String,
    pub note: Option<String>,
    pub ok: bool,
    pub resolved: Option<ResolvedTargetInfo>,
}

/// Report returned by the hands executor after running a [`Job`].
#[derive(Clone, Debug)]
pub struct Report {
    pub call: String,
    pub tool: String,
    pub answer: Value,
    pub view: Option<View>,
    pub pictures: Vec<Picture>,
    pub resolved_targets: Vec<ResolvedTargetInfo>,
    pub from_url: Option<String>,
    pub to_url: Option<String>,
    pub new_tab: bool,
}

/// Visual close-up inspection request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LookRequest {
    #[serde(default)]
    pub screen: Option<usize>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub area: Option<[f64; 4]>,
}

/// Media transport playback action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackAction {
    Status,
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    VolumeUp,
    VolumeDown,
    Mute,
    SetVolume(u8),
}

/// Media transport playback request with an optional platform player identifier.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackRequest {
    pub action: PlaybackAction,
    #[serde(default)]
    pub player: Option<String>,
}

/// Platform script/command execution request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgramRequest {
    pub source: String,
    pub timeout_ms: Option<u64>,
}

/// Direct native host function invocation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NativeCall {
    pub name: String,
    pub args: Value,
}

/// High-level OS system operation request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SystemRequest {
    pub action: String,
    pub args: Value,
}

/// Portable work payload submitted to the host hands queue.
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Steps(Plan),
    Batch(Batch),
    Look(LookRequest),
    Read(Passage),
    Playback(PlaybackRequest),
    Program(ProgramRequest),
    Native(Vec<NativeCall>),
    OpenUrl(String),
    System(SystemRequest),
}

/// One queued tool call paired with its provider call identifier.
#[derive(Clone, Debug)]
pub struct Job {
    pub call: String,
    pub tool: String,
    pub goal: String,
    pub work: Work,
    pub rejected_targets: Vec<RejectedTarget>,
    pub pre_vet_answered: bool,
    pub changes_state: bool,
    pub resolved_doubted: bool,
}

/// Static capabilities and host-specific prompt notes reported by a platform host.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostCapabilities {
    pub platform: String,
    pub has_shell: bool,
    pub shell_label: String,
    pub has_multi_window: bool,
    pub has_media_transport: bool,
    pub has_overlay: bool,
    pub system_prompt_host_notes: String,
    pub program_tool_notes: String,
    #[serde(default)]
    pub program_vet_notes: String,
    pub user_folders: Vec<(String, String)>,
}

/// One entry in a host-supplied model chain.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSpec {
    pub id: String,
    pub api_name: String,
    pub provider: String,
}

/// Model assignments supplied by the host catalog without embedding catalog files in core.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCatalog {
    pub live_api_model: String,
    #[serde(default)]
    pub live_max_output_tokens: Option<u32>,
    pub working: Vec<ModelSpec>,
    pub stuck: Vec<ModelSpec>,
    pub thinking: Vec<ModelSpec>,
    pub painting: Vec<ModelSpec>,
    pub decision_model: String,
    pub groq_search_model: Option<String>,
    pub gemini_search_model: String,
}
