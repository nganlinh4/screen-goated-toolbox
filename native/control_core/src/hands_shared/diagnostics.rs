//! Record what was attempted and why it ended. The report itself can contain
//! document text and window titles, so only emit fixed labels and counts.

use std::time::Instant;

use super::{CHANGED_NOTHING, PLACE_WAS_USED};
use crate::key::Button;
use crate::steps::{Action, Step};
use crate::trace_event;
use crate::types::Trouble;

pub fn action_kind(action: &Action) -> &'static str {
    match action {
        Action::Click {
            button: Button::Right,
            ..
        } => "right_click",
        Action::Click {
            button: Button::Middle,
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

pub fn target_shape(step: &Step) -> &'static str {
    match (
        step.target.id.is_some(),
        step.target.name.is_some(),
        step.target.point.is_some(),
    ) {
        (true, _, _) => "id",
        (false, true, true) => "name_and_point",
        (false, true, false) => "name",
        (false, false, true) => "point",
        (false, false, false) => "none",
    }
}

pub fn outcome_label(result: &Result<Option<String>, Trouble>) -> &'static str {
    match result {
        Ok(Some(note)) if note.contains(CHANGED_NOTHING) => "no_visible_change",
        Ok(Some(note)) if note.contains(PLACE_WAS_USED) => "coordinate_fallback",
        Ok(_) => "executed",
        Err(Trouble::Problem(reason, _)) => reason,
        Err(Trouble::Stopped(_)) => "stopped",
    }
}

/// Trace start, outcome, and elapsed duration for one executed [`Step`].
pub fn trace_step(
    index: usize,
    step: &Step,
    run: impl FnOnce() -> Result<Option<String>, Trouble>,
) -> Result<Option<String>, Trouble> {
    let action = action_kind(&step.action);
    let target = target_shape(step);
    let start = Instant::now();
    trace_event!("event=step_start index={index} action={action} target={target}");
    let result = run();
    let outcome = outcome_label(&result);
    if let Err(Trouble::Stopped(why)) = &result {
        trace_event!("event=stopped reason={why:?}");
    }
    trace_event!(
        "event=step_end index={index} action={action} outcome={outcome} duration_ms={}",
        start.elapsed().as_millis()
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::Target;
    use crate::types::Stopped;

    #[test]
    fn maps_action_target_and_outcome_labels() {
        let step = Step {
            action: Action::Click {
                button: Button::Right,
                times: 1,
            },
            target: Target {
                id: None,
                name: Some("Menu".to_string()),
                point: Some((10.0, 20.0)),
            },
            is_optional: false,
        };
        assert_eq!(action_kind(&step.action), "right_click");
        assert_eq!(target_shape(&step), "name_and_point");
        assert_eq!(
            outcome_label(&Ok(Some(format!("x {CHANGED_NOTHING}")))),
            "no_visible_change"
        );
        assert_eq!(
            outcome_label(&Err(Trouble::Stopped(Stopped::EscapePressed))),
            "stopped"
        );
    }
}
