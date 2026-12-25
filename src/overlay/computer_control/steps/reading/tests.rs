use serde_json::json;

use super::*;
use crate::overlay::computer_control::steps::steps_schema;

fn one(step: Value) -> Result<Step, String> {
    parse(&json!({ "steps": [step] })).map(|mut plan| plan.steps.remove(0))
}

#[test]
fn on_and_off_need_something_to_switch() {
    let step = one(json!({"action": "turn_on", "target": "Word wrap"})).unwrap();
    assert_eq!(step.action, Action::Switch { on: true });
    assert_eq!(step.describe(&step.target.label()), "turn on \"Word wrap\"");
    assert!(one(json!({"action": "turn_off"})).is_err());
}

#[test]
fn a_click_needs_a_name_or_a_place() {
    let step = one(json!({"action": "click", "target": "Save", "x": 10, "y": 20.0})).unwrap();
    assert_eq!(step.target.name.as_deref(), Some("Save"));
    assert_eq!(step.target.point, Some((10.0, 20.0)));
    assert!(one(json!({"action": "click", "x": 5, "y": 5})).is_ok());
    let by_id = one(json!({"action": "click", "id": 14})).unwrap();
    assert_eq!(by_id.target.id, Some(14));
    assert_eq!(by_id.target.name, None);
    let hash_target = one(json!({"action": "click", "target": "#7 Save"})).unwrap();
    assert_eq!(hash_target.target.id, Some(7));
    assert_eq!(hash_target.target.name.as_deref(), Some("Save"));
    let hash_only = one(json!({"action": "click", "target": "#9"})).unwrap();
    assert_eq!(hash_only.target.id, Some(9));
    assert_eq!(hash_only.target.name, None);
    let text_fallback = one(json!({"action": "click", "text": "Home"})).unwrap();
    assert_eq!(text_fallback.target.name.as_deref(), Some("Home"));
    let short_label_with_pos =
        one(json!({"action": "click", "id": 54, "text": "New Game", "x": 450, "y": 425})).unwrap();
    assert_eq!(
        short_label_with_pos.target.name.as_deref(),
        Some("New Game")
    );
    assert!(
        one(json!({"action": "click", "id": 22, "text": "console.log(1)", "x": 46, "y": 106}))
            .is_err()
    );
    assert!(one(json!({"action": "click", "target": "Input", "text": "hello"})).is_err());
    assert!(one(json!({"action": "click", "text": "a = 1; b()"})).is_err());
    let middle = one(json!({"action": "middle_click", "x": 500, "y": 500})).unwrap();
    assert_eq!(
        middle.action,
        Action::Click {
            button: Button::Middle,
            times: 1
        }
    );
    let hover = one(json!({"action": "hover", "x": 400, "y": 500})).unwrap();
    assert_eq!(hover.action, Action::Hover);
    let smooth =
        one(json!({"action": "keep_scrolling", "direction": "down", "amount": 2})).unwrap();
    assert_eq!(
        smooth.action,
        Action::KeepScrolling {
            direction: Direction::Down,
            speed: 2
        }
    );
    let tab_ignores_id = one(json!({"action": "select_tab", "id": 373, "text": "Docs"})).unwrap();
    assert_eq!(tab_ignores_id.target.id, None);
    let error = one(json!({"action": "click", "target": " "})).unwrap_err();
    assert!(error.starts_with("step 1: give the control id"), "{error}");
}

#[test]
fn continuous_motion_and_hold_actions_parse_and_bound_inputs() {
    let path = one(json!({
        "action": "move_path",
        "points": [[100, 200], [300, 250], [500, 200]],
        "hold": true,
        "duration_ms": 600
    }))
    .unwrap();
    assert!(matches!(
        path.action,
        Action::MovePath {
            hold_button: Some(Button::Left),
            duration_ms: 600,
            ..
        }
    ));
    assert!(one(json!({"action": "move_path", "points": [[100, 200]]})).is_err());

    let rel = one(json!({"action": "move_relative", "dx": 120, "dy": -40})).unwrap();
    assert_eq!(
        rel.action,
        Action::MoveRelative {
            dx: 120,
            dy: -40,
            hold_button: None,
            duration_ms: 200
        }
    );
    assert!(one(json!({"action": "move_relative", "dx": 0, "dy": 0})).is_err());

    let hold = one(json!({"action": "hold_key", "text": "w", "duration_ms": 900})).unwrap();
    assert!(matches!(
        hold.action,
        Action::HoldKey {
            duration_ms: 900,
            ..
        }
    ));

    assert_eq!(
        one(json!({"action": "mouse_down", "button": "right"}))
            .unwrap()
            .action,
        Action::MouseDown {
            button: Button::Right
        }
    );
    assert_eq!(
        one(json!({"action": "mouse_up"})).unwrap().action,
        Action::MouseUp {
            button: Button::Left
        }
    );
}

#[test]
fn places_outside_the_picture_are_refused() {
    assert!(one(json!({"action": "click", "x": 1400, "y": 20})).is_err());
    assert!(one(json!({"action": "drag", "target": "a", "to_x": -1, "to_y": 2})).is_err());
}

#[test]
fn nowhere_is_no_place() {
    let step = one(json!({"action": "type", "text": "a", "x": 0, "y": 0})).unwrap();
    assert_eq!(step.target, Target::default());
}

#[test]
fn typing_goes_on_where_the_click_was() {
    let steps = parse_steps(&json!({"steps": [
        {"action": "click", "target": "A1", "x": 13, "y": 243},
        {"action": "type", "text": "a", "x": 13, "y": 243},
        {"action": "press", "text": "enter"},
        {"action": "type", "text": "b", "x": 13, "y": 243},
        {"action": "type", "text": "c", "x": 13, "y": 300},
        {"action": "click", "x": 13, "y": 300}
    ]}))
    .unwrap();
    let places: Vec<bool> = steps
        .iter()
        .map(|step| step.target.point.is_some())
        .collect();
    assert_eq!(places, [true, false, false, false, true, true]);
}

#[test]
fn only_keys_without_consequences_run_on() {
    let steps = parse_steps(&json!({"steps": [
        {"action": "type", "text": "a"},
        {"action": "press", "text": "tab"},
        {"action": "type", "text": "b"},
        {"action": "press", "text": "ctrl+n"},
        {"action": "type", "text": "c"},
        {"action": "type", "text": "d", "target": "Name"}
    ]}))
    .unwrap();
    let on: Vec<bool> = steps
        .windows(2)
        .map(|pair| pair[0].keys_go_on_in(&pair[1]))
        .collect();
    assert_eq!(on, [true, true, true, false, false]);
}

#[test]
fn text_goes_on_only_in_the_same_field() {
    let steps = parse_steps(&json!({"steps": [
        {"action": "replace_text", "text": "1"},
        {"action": "type", "text": "2"},
        {"action": "press", "text": "end"},
        {"action": "type", "text": "3"},
        {"action": "press", "text": "tab"},
        {"action": "type", "text": "4\t"},
        {"action": "type", "text": "5"}
    ]}))
    .unwrap();
    let on: Vec<bool> = steps
        .windows(2)
        .map(|pair| pair[0].types_on_in(&pair[1]))
        .collect();
    assert_eq!(on, [true, true, true, true, false, false]);
}

#[test]
fn a_place_written_as_the_name_is_a_place() {
    for target in ["500,300", "500, 300", "500 300"] {
        let step = one(json!({"action": "click", "target": target})).unwrap();
        assert_eq!(
            (step.target.name, step.target.point),
            (None, Some((500.0, 300.0)))
        );
    }
    for target in ["1,200 won", "12", "2026, 7 May", "5000,300"] {
        let step = one(json!({"action": "click", "target": target})).unwrap();
        assert_eq!(step.target.name.as_deref(), Some(target));
    }
}

#[test]
fn one_bad_step_refuses_the_whole_request() {
    let error = parse(&json!({"steps": [
        {"action": "click", "target": "File"},
        {"action": "press", "text": "ctrl+nonsense"}
    ]}))
    .unwrap_err();
    assert!(error.starts_with("step 2:"), "{error}");
    assert!(parse(&json!({"steps": []})).is_err());
    assert!(parse(&json!({})).is_err());
    let many = vec![json!({"action": "scroll"}); MOST_STEPS + 1];
    assert!(parse(&json!({ "steps": many })).is_err());
}

#[test]
fn typed_spaces_are_text_and_amounts_are_bounded() {
    let step = one(json!({"action": "type", "text": " "})).unwrap();
    assert_eq!(
        step.action,
        Action::Type {
            text: " ".to_string(),
            replace: false
        }
    );
    assert_eq!(
        one(json!({"action": "scroll", "direction": "up", "amount": 9999}))
            .unwrap()
            .action,
        Action::Scroll {
            direction: Direction::Up,
            notches: 60
        }
    );
}

#[test]
fn close_tab_parses_with_or_without_title_and_owner() {
    assert_eq!(
        one(json!({"action": "close_tab", "text": "Docs"}))
            .unwrap()
            .action,
        Action::CloseTab {
            tab: Some("Docs".to_string()),
            window: None
        }
    );
    assert_eq!(
        one(json!({"action": "close_tab"})).unwrap().action,
        Action::CloseTab {
            tab: None,
            window: None
        }
    );
    assert_eq!(
        one(json!({"action": "close_tab", "window": "Browser"}))
            .unwrap()
            .action,
        Action::CloseTab {
            tab: None,
            window: Some("Browser".to_string())
        }
    );
}

#[test]
fn every_declared_action_can_be_parsed() {
    let steps = steps_schema();
    for action in steps["items"]["properties"]["action"]["enum"]
        .as_array()
        .unwrap()
    {
        let name = action.as_str().unwrap();
        let mut step = json!({"action": name, "target": "a", "to": "b"});
        if matches!(
            name,
            "type"
                | "replace_text"
                | "press"
                | "hold_key"
                | "open"
                | "switch_to"
                | "select_tab"
                | "close_tab"
        ) {
            step["text"] = json!(if matches!(name, "press" | "hold_key") {
                "tab"
            } else {
                "Paint"
            });
        }
        if name == "move_path" {
            step["points"] = json!([[100, 100], [200, 200]]);
        }
        if name == "move_relative" {
            step["dx"] = json!(20);
            step["dy"] = json!(-10);
        }
        one(step).unwrap_or_else(|error| panic!("{action}: {error}"));
    }
}

#[test]
fn a_table_keeps_its_rows() {
    let plan = parse(&json!({ "app": " Excel ", "steps": [{
        "action": "type", "table": [["River", "km"], ["Long\tone", 3690]]
    }]}))
    .unwrap();
    assert_eq!(plan.app.as_deref(), Some("Excel"));
    let Action::Type { text, .. } = &plan.steps[0].action else {
        panic!("not a type step");
    };
    assert_eq!(text, "River\tkm\nLong one\t3690");
}

#[test]
fn a_table_without_content_is_none() {
    for table in [json!([]), json!([[]]), json!([["", null], [" "]])] {
        let step = one(json!({"action": "type", "table": table, "text": "a"})).unwrap();
        assert!(matches!(step.action, Action::Type { text, .. } if text == "a"));
        assert!(one(json!({"action": "type", "table": table})).is_err());
    }
}

#[test]
fn a_place_is_not_part_of_a_name() {
    assert_eq!(without_place("Rotate x=564 y=290"), "Rotate");
    assert_eq!(without_place("Save as type: 258,391"), "Save as type:");
    assert_eq!(without_place("Budget 2026"), "Budget 2026");
    assert_eq!(without_place("1,250"), "1,250");
}
