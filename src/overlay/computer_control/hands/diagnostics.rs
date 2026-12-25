//! Record what was attempted and why it ended. The report itself can contain
//! document text and window titles, so only emit fixed labels and counts.

use super::{CHANGED_NOTHING, PLACE_WAS_USED, Trouble};
use crate::overlay::computer_control::{
    steps::{Action, Step},
    trace,
};
use std::time::Instant;

pub(super) fn kind(action: &Action) -> &'static str {
    match action {
        Action::Click {
            button: super::input::Button::Right,
            ..
        } => "right_click",
        Action::Click {
            button: super::input::Button::Middle,
            ..
        } => "middle_click",
        Action::Click { times: 2, .. } => "double_click",
        Action::Click { .. } => "click",
        Action::Hover => "hover",
        Action::Switch { on: true } => "turn_on",
        Action::Switch { on: false } => "turn_off",
        Action::Type { replace: true, .. } => "replace",
        Action::Type { .. } => "type",
        Action::Press { .. } => "press",
        Action::HoldKey { .. } => "hold_key",
        Action::Scroll { .. } => "scroll",
        Action::ScrollTo { .. } => "scroll_to",
        Action::KeepScrolling { .. } => "keep_scrolling",
        Action::Drag { .. } => "drag",
        Action::MovePath { .. } => "move_path",
        Action::MoveRelative { .. } => "move_relative",
        Action::MouseDown { .. } => "mouse_down",
        Action::MouseUp { .. } => "mouse_up",
        Action::Open { .. } => "open",
        Action::SwitchTo { .. } => "switch_to",
        Action::SelectTab { .. } => "select_tab",
        Action::CloseTab { .. } => "close_tab",
        Action::WaitFor { .. } => "wait_for",
        Action::ReadText { .. } => "read_text",
        Action::PointAt => "point_at",
    }
}

pub(super) fn step(
    index: usize,
    step: &Step,
    run: impl FnOnce() -> Result<Option<String>, Trouble>,
) -> Result<Option<String>, Trouble> {
    let action = kind(&step.action);
    let target = match (
        step.target.id.is_some(),
        step.target.name.is_some(),
        step.target.point.is_some(),
    ) {
        (true, _, _) => "id",
        (false, true, true) => "name_and_point",
        (false, true, false) => "name",
        (false, false, true) => "point",
        (false, false, false) => "none",
    };
    let start = Instant::now();
    trace::event!("event=step_start index={index} action={action} target={target}");
    let result = run();
    let outcome = match &result {
        Ok(Some(note)) if note.contains(CHANGED_NOTHING) => "no_visible_change",
        Ok(Some(note)) if note.contains(PLACE_WAS_USED) => "coordinate_fallback",
        Ok(_) => "executed",
        Err(Trouble::Problem(reason, _)) => reason,
        Err(Trouble::Stopped(why)) => {
            trace::event!("event=stopped reason={why:?}");
            "stopped"
        }
    };
    trace::event!(
        "event=step_end index={index} action={action} outcome={outcome} duration_ms={}",
        start.elapsed().as_millis()
    );
    result
}
