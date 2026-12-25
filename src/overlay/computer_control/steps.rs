//! The steps the model may ask for, checked before anything moves.

pub(super) mod batch;
mod reading;

use serde_json::{Value, json};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_TAB};

use super::hands::input::{Button, Direction};
use super::hands::keys::only_moves;

pub(super) use reading::{only_a_place, parse, positive_id, split_id_prefix, without_place};

/// What a step works on: an indexed control `#id`, a name read on the screen,
/// a place, or any combination.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Target {
    pub id: Option<u32>,
    pub name: Option<String>,
    /// 0 to 1000 across the picture the model last saw.
    pub point: Option<(f64, f64)>,
}

impl Target {
    /// Whether it is the control that a pass of a batch is about.
    pub(super) fn is_it(&self) -> bool {
        self.name.as_deref() == Some(batch::IT)
    }

    pub(super) fn is_given(&self) -> bool {
        self.id.is_some() || self.name.is_some() || self.point.is_some()
    }

    pub(super) fn label(&self) -> String {
        match (&self.name, self.id, self.point) {
            (Some(name), _, _) => format!("{name:?}"),
            (None, Some(id), _) => format!("#{id}"),
            (None, None, Some((x, y))) => format!("the spot {x:.0},{y:.0}"),
            (None, None, None) => "the current place".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    Click {
        button: Button,
        times: u32,
    },
    /// Click it unless it is that way already.
    Switch {
        on: bool,
    },
    Type {
        text: String,
        replace: bool,
    },
    Press {
        keys: String,
        chords: Vec<Vec<VIRTUAL_KEY>>,
    },
    Scroll {
        direction: Direction,
        notches: u32,
    },
    /// Bring words of the page or document in front into view, wherever they are.
    ScrollTo {
        words: String,
    },
    /// Scroll smoothly and continuously until the user speaks, takes the mouse,
    /// or the end is reached. `speed` runs from 1 (slowest) to 10 (fastest).
    KeepScrolling {
        direction: Direction,
        speed: u32,
    },
    /// Move the mouse pointer over a target without clicking to reveal hover
    /// controls, tooltips, or dropdowns.
    Hover,
    Drag {
        to: Target,
    },
    /// Smooth Catmull-Rom pointer trajectory across 2..=64 normalized waypoints,
    /// optionally holding a mouse button down across the entire sweep.
    MovePath {
        points: Vec<(f64, f64)>,
        hold_button: Option<Button>,
        duration_ms: u32,
    },
    /// Smooth relative Win32 pointer motion (`dx`, `dy` pixels) for pointer-locked
    /// canvases/viewports or directional steering.
    MoveRelative {
        dx: i32,
        dy: i32,
        hold_button: Option<Button>,
        duration_ms: u32,
    },
    /// Press and hold a mouse button across subsequent steps in this batch.
    MouseDown {
        button: Button,
    },
    /// Release a mouse button.
    MouseUp {
        button: Button,
    },
    /// Hold a key or key chord continuously for `duration_ms` (50..=4000 ms).
    HoldKey {
        keys: String,
        chord: Vec<VIRTUAL_KEY>,
        duration_ms: u32,
    },
    Open {
        what: String,
        /// Another name the model gave for the same thing.
        also: Option<String>,
    },
    SwitchTo {
        window: String,
    },
    SelectTab {
        tab: String,
        window: Option<String>,
    },
    CloseTab {
        tab: Option<String>,
        window: Option<String>,
    },
    WaitFor {
        seconds: u32,
    },
    /// Put the text of its target, or of what is in front, into the report.
    ReadText {
        /// Only what stands around these words.
        words: Option<String>,
    },
    PointAt,
}

impl Action {
    /// Whether it means something that has a place on the screen.
    pub(super) fn needs_target(&self) -> bool {
        matches!(
            self,
            Self::Click { .. }
                | Self::Hover
                | Self::Switch { .. }
                | Self::Drag { .. }
                | Self::PointAt
        )
    }

    /// Whether it moves the mouse or presses keys.
    pub(super) fn uses_input(&self) -> bool {
        !matches!(
            self,
            Self::Open { .. }
                | Self::SwitchTo { .. }
                | Self::SelectTab { .. }
                | Self::WaitFor { .. }
                | Self::ScrollTo { .. }
                | Self::ReadText { .. }
                | Self::PointAt
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Step {
    pub action: Action,
    pub target: Target,
    /// Left out when its target is not there.
    pub is_optional: bool,
}

impl Step {
    /// One plain sentence for the safety check, the log line and the model.
    pub(super) fn describe(&self, target: &str) -> String {
        match &self.action {
            Action::Click {
                button: Button::Right,
                ..
            } => format!("right-click {target}"),
            Action::Click {
                button: Button::Middle,
                ..
            } => format!("middle-click {target}"),
            Action::Click { times: 2, .. } => format!("double-click {target}"),
            Action::Click { .. } => format!("click {target}"),
            Action::Hover => format!("hover over {target}"),
            Action::Switch { on: true } => format!("turn on {target}"),
            Action::Switch { on: false } => format!("turn off {target}"),
            Action::Type { replace: true, .. } => format!("replace the text in {target}"),
            Action::Type { .. } => format!("type into {target}"),
            Action::Press { keys, .. } => format!("press {keys} in {target}"),
            Action::Scroll { direction, notches } => {
                format!(
                    "scroll {} by {notches} notches at {target}",
                    direction.word()
                )
            }
            Action::ScrollTo { words } => format!("scroll to {words:?}"),
            Action::KeepScrolling { direction, .. } => {
                format!("keep scrolling {} at {target}", direction.word())
            }
            Action::Drag { to } => format!("drag {target} to {}", to.label()),
            Action::MovePath {
                points,
                hold_button,
                ..
            } => {
                let verb = if hold_button.is_some() {
                    "stroke"
                } else {
                    "move"
                };
                format!("{verb} along {} waypoints", points.len())
            }
            Action::MoveRelative { dx, dy, .. } => format!("move pointer by ({dx},{dy})"),
            Action::MouseDown { .. } => format!("hold mouse down at {target}"),
            Action::MouseUp { .. } => format!("release mouse at {target}"),
            Action::HoldKey {
                keys, duration_ms, ..
            } => format!("hold {keys} for {duration_ms}ms"),
            Action::Open { what, .. } => format!("open {what}"),
            Action::SwitchTo { window } => format!("switch to {window}"),
            Action::SelectTab { tab, window } => match window {
                Some(title) => format!("select existing tab {tab:?} in {title:?}"),
                None => format!("select existing tab {tab:?}"),
            },
            Action::CloseTab { window, .. } => match window {
                Some(title) => format!("close existing tab {target} in {title:?}"),
                None => format!("close existing tab {target}"),
            },
            Action::WaitFor { .. } => format!("wait for {target}"),
            Action::ReadText { .. } if self.target.is_given() => {
                format!("read the text of {target}")
            }
            Action::ReadText { .. } => "read the text in front".to_string(),
            Action::PointAt => format!("point at {target}"),
        }
    }

    /// Whether `next` only types on where this step leaves the cursor.
    pub(super) fn keys_go_on_in(&self, next: &Step) -> bool {
        let stays_in_place = match &self.action {
            Action::Type { .. } => true,
            Action::Press { chords, .. } => chords.iter().all(|chord| only_moves(chord)),
            _ => false,
        };
        stays_in_place
            && !next.target.is_given()
            && matches!(next.action, Action::Type { .. } | Action::Press { .. })
    }

    /// Whether `next` types on in the same field, behind what is there by then.
    pub(super) fn types_on_in(&self, next: &Step) -> bool {
        let leaves_field = match &self.action {
            Action::Type { text, .. } => text.ends_with(['\t', '\n']),
            Action::Press { chords, .. } => chords.iter().any(|chord| chord.contains(&VK_TAB)),
            _ => false,
        };
        self.keys_go_on_in(next) && !leaves_field
    }
}

/// All of them in one line, with their targets as the model named them.
pub(super) fn described(steps: &[Step]) -> String {
    let steps: Vec<String> = steps
        .iter()
        .map(|step| step.describe(&step.target.label()))
        .collect();
    steps.join(", ")
}

/// What one request asks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Plan {
    /// The app the keys are meant for.
    pub app: Option<String>,
    pub steps: Vec<Step>,
}

/// How steps are written, for every tool that takes them.
pub(super) fn steps_schema() -> Value {
    let text = |description: &str| json!({"type": "STRING", "description": description});
    let number = |description: &str| json!({"type": "INTEGER", "description": description});
    json!({
                "type": "ARRAY",
                "items": { "type": "OBJECT", "required": ["action"], "properties": {
                    "action": { "type": "STRING", "description": "select_tab activates an existing tab by title \
                        without navigation. close_tab closes an existing tab by title (restoring the previous active \
                        tab when closing a background tab; always pass each explicit tab title when closing multiple \
                        tabs) without clicking coordinates. switch_to activates an existing window by title. \
                        hover glides the mouse pointer to a target without clicking to reveal auto-hiding controls, \
                        menus, or tooltips. middle_click performs a middle mouse click. click invokes a control. \
                        Use turn_on or turn_off for binary states. read_text puts the text of the page or window \
                        in front, or of its target, into the report; it is how a batch finds something out. scroll_to brings words from the text of the page \
                        in front into view at once, from anywhere in it. keep_scrolling performs smooth continuous \
                        high-resolution scrolling (amount 1..10, default 3). move_path sweeps the pointer smoothly \
                        through 2..=64 [x,y] waypoints in points (set hold=true to drag/draw continuously along the \
                        curve; duration_ms 80..5000). move_relative sends smooth relative mouse deltas dx, dy \
                        (-2000..2000) for pointer-locked viewports or steering. mouse_down/mouse_up hold and release \
                        a button across steps in one batch. hold_key holds a key or chord in text continuously for \
                        duration_ms (50..4000). wait_for waits up to amount seconds, waking early when target appears \
                        or when a screen change settles (attaching chronological motion frames). Use gather to \
                        inspect content.", "enum": [
                        "select_tab", "close_tab", "click", "double_click", "right_click", "middle_click", "hover",
                        "turn_on", "turn_off", "type", "replace_text", "press", "hold_key",
                        "scroll", "scroll_to", "keep_scrolling", "drag", "move_path", "move_relative",
                        "mouse_down", "mouse_up", "open", "switch_to", "wait_for", "read_text", "point_at"
                    ]},
                    "id": number("Optional control #id from the latest screen notes. Pair with target name; omit if not listed with a #id in the latest notes."),
                    "target": text("Name of the control as it reads on the screen or in the \
                        latest screen notes. Include x and y when available, and id when listed."),
                    "x": number("0 to 1000, left to right, in the latest picture"),
                    "y": number("0 to 1000, top to bottom"),
                    "text": text("For select_tab or close_tab, tab title or unique part (optional for \
                        close_tab to close the active tab). For switch_to, window title. For scroll_to, a few \
                        words of one line, exactly as in the text of the page. For read_text, optional words to read around. \
                        Also content for typing, key sequence for press/hold_key, resource name or path for open."),
                    "window": text("Optional owner title for select_tab or close_tab. Omit unless known."),
                    "optional": { "type": "BOOLEAN", "description": "true: go on without this step when its target is not there" },
                    "table": { "type": "ARRAY", "items": {
                        "type": "ARRAY", "items": { "type": "STRING" }
                    }, "description": "type, replace_text: rows of cells, in place of text" },
                    "direction": { "type": "STRING", "enum": ["up", "down", "left", "right"] },
                    "amount": number("Wheel notches for scroll, smooth speed 1..10 for keep_scrolling (1 slowest, 3 reading, 10 fast), or maximum seconds for wait_for."),
                    "to": text("drag: name of the place to drop on"),
                    "to_x": number("drag: 0 to 1000"),
                    "to_y": number("drag: 0 to 1000"),
                    "points": { "type": "ARRAY", "items": {
                        "type": "ARRAY", "items": { "type": "INTEGER" }
                    }, "description": "move_path: 2..=64 [x, y] waypoints in 0..1000 coordinates" },
                    "hold": { "type": "BOOLEAN", "description": "move_path or move_relative: true holds left mouse button down across the motion and releases cleanly on completion" },
                    "button": { "type": "STRING", "enum": ["left", "right", "middle"], "description": "Optional mouse button for mouse_down, mouse_up, move_path, or move_relative (default left)" },
                    "duration_ms": number("Duration in milliseconds for move_path (80..5000, default 450), move_relative (40..3000, default 200), or hold_key (50..4000, default 400)"),
                    "dx": number("move_relative: horizontal relative delta in pixels (-2000..2000)"),
                    "dy": number("move_relative: vertical relative delta in pixels (-2000..2000)")
                }}
    })
}
