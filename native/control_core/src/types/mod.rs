//! Core portable data models for screens, UI trees, page text, views, and work items.

mod geometry;
mod page_text;
mod work;

use serde::{Deserialize, Serialize};

pub use geometry::{Area, Screen};
pub use page_text::PageText;
pub use work::{
    HostCapabilities, Job, LookRequest, ModelCatalog, ModelSpec, NativeCall, Outcome,
    PlaybackAction, PlaybackRequest, ProgramRequest, RejectedTarget, Report, ResolvedTargetInfo,
    StepResult, Stopped, SystemRequest, Trouble, Work,
};

/// One accessibility or OCR control element normalized across platforms.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Control {
    pub name: String,
    /// Normalized kind label (e.g. `button`, `link`, `text field`); empty for containers.
    pub kind: String,
    /// Ordering rank when listing controls to the model.
    pub rank: usize,
    pub area: Area,
    pub enabled: bool,
    pub password: bool,
    pub focused: bool,
    pub state: String,
    pub actionable: bool,
    pub editable: bool,
    pub selected: bool,
    pub is_offscreen: bool,
    /// Platform-stable identifier string when exposed by the app/accessibility tree.
    pub mark: Option<String>,
    /// Destination link URL when exposed by the accessibility tree.
    pub href: Option<String>,
    /// Enclosing entry/container name when known.
    pub owner: Option<String>,
}

/// Compact numbered summary of one interactive control shown in a [`Snapshot`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlSummary {
    pub id: usize,
    pub kind: String,
    pub name: String,
    pub area: Area,
    pub owner: Option<String>,
    pub mark: Option<String>,
    pub href: Option<String>,
    pub actionable: bool,
    pub editable: bool,
    pub selected: bool,
    pub is_offscreen: bool,
    pub state: String,
    pub focused: bool,
    pub x: i32,
    pub y: i32,
    /// True when another listed control of the same kind shares this name.
    pub has_namesake: bool,
}

impl std::fmt::Debug for ControlSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "#{} {} {:?} {},{}",
            self.id, self.kind, self.name, self.x, self.y
        )
    }
}

/// Summary of an open application window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSummary {
    pub handle: u64,
    /// Host-issued window identity understood by the host focus executor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    pub title: String,
    pub program: String,
    pub area: Option<Area>,
    pub in_front: bool,
    pub minimized: bool,
    pub maximized: bool,
}

/// Summary of an open window/browser tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabSummary {
    pub title: String,
    pub selected: bool,
    pub owner_handle: u64,
}

/// Structured inventory accompanying a screenshot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub windows: Vec<WindowSummary>,
    /// Handles aligned with `windows`.
    pub handles: Vec<u64>,
    pub tabs: Vec<TabSummary>,
    pub controls: Vec<ControlSummary>,
    pub url: Option<String>,
    pub cursor: Option<(i32, i32)>,
    pub media: Option<String>,
    pub overlays: Option<String>,
}

/// One captured view of the active screen ready to send to the model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub screen: Screen,
    pub front_id: u64,
    pub front_title: String,
    pub jpeg: Vec<u8>,
    pub notes: String,
    pub glance: Vec<u8>,
    pub snapshot: Snapshot,
}

/// An auxiliary JPEG frame paired with a short label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub label: String,
    pub jpeg: Vec<u8>,
}

/// What slice of the foreground page text to read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passage {
    pub query: Option<String>,
    pub from: usize,
}
