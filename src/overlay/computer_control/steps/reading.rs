//! Reads the steps a model wrote. Nothing runs unless all of them are valid.

use serde_json::Value;

use super::{Action, Plan, Step, Target};
use crate::overlay::computer_control::hands::input::{Button, Direction};
use crate::overlay::computer_control::hands::keys::parse_key_sequence;

const MOST_STEPS: usize = 20;
const MOST_TEXT_CHARS: usize = 8_000;
const MOST_SCROLL_NOTCHES: i64 = 60;
const MOST_WAIT_SECONDS: i64 = 30;

/// Read one request.
pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Plan, String> {
    let app = args.get("app").and_then(Value::as_str).map(str::trim);
    Ok(Plan {
        app: app.filter(|app| !app.is_empty()).map(str::to_string),
        steps: parse_steps(args)?,
    })
}

fn parse_steps(args: &Value) -> Result<Vec<Step>, String> {
    let steps = args
        .get("steps")
        .and_then(Value::as_array)
        .filter(|steps| !steps.is_empty())
        .ok_or("steps is missing or empty")?;
    if steps.len() > MOST_STEPS {
        return Err(format!("too many steps; send at most {MOST_STEPS} at once"));
    }
    let outer_target = (steps.len() == 1)
        .then(|| {
            args.get("target")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .flatten();
    steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let mut owned;
            let step = if let Some(target) = outer_target
                && step.get("target").and_then(Value::as_str).is_none()
                && step.is_object()
            {
                owned = step.clone();
                owned["target"] = Value::String(target.to_string());
                &owned
            } else {
                step
            };
            parse_step(step).map_err(|error| format!("step {}: {error}", index + 1))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(without_repeated_places)
}

/// The model repeats the place of a click on the steps that go on there. It is
/// a rough place: clicking it again can hit the neighbour of what was named.
fn without_repeated_places(mut steps: Vec<Step>) -> Vec<Step> {
    let mut latest = None;
    for step in &mut steps {
        let place = step.target.point;
        let goes_on = matches!(step.action, Action::Type { .. } | Action::Press { .. });
        if goes_on && step.target.id.is_none() && step.target.name.is_none() && place == latest {
            step.target.point = None;
        }
        latest = place.or(latest);
    }
    steps
}

fn parse_step(step: &Value) -> Result<Step, String> {
    let words = |field: &str| {
        step.get(field)
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
    };
    let need = |field: &str| {
        words(field)
            .map(str::to_string)
            .ok_or_else(|| format!("{field} is missing"))
    };
    let whole = |field: &str| step.get(field).and_then(Value::as_f64).map(|n| n as i64);
    let action = words("action").ok_or("action is missing")?;
    let takes_control_id = !matches!(
        action,
        "select_tab" | "close_tab" | "switch_to" | "open" | "scroll_to"
    );
    let pointer_only_action = matches!(
        action,
        "click"
            | "double_click"
            | "right_click"
            | "middle_click"
            | "hover"
            | "turn_on"
            | "turn_off"
            | "point_at"
    );
    if pointer_only_action
        && let Some(extra_text) = words("text")
        && (words("target").is_some()
            || extra_text.contains(['=', ';', '(', '{', '\n'])
            || extra_text.chars().count() > 28)
    {
        return Err(format!(
            "{action} does not type text; use action \"type\" or \"replace_text\" to enter text into a field, or omit \"text\" and put the visible label in \"target\""
        ));
    }
    let raw_target =
        words("target").or_else(|| pointer_only_action.then(|| words("text")).flatten());
    let (prefix_id, stripped_name) = raw_target.map(split_id_prefix).unwrap_or((None, None));
    let id = takes_control_id
        .then(|| positive_id(step, "id").or(prefix_id))
        .flatten();
    let name = stripped_name
        .map(|s| without_place(&s))
        .filter(|s| !s.is_empty());
    let place = name.as_deref().and_then(only_a_place);
    let is_optional = step["optional"] == true;
    let mut target = Target {
        id,
        name: name.filter(|_| place.is_none()),
        // An impossible place does no harm where there is a name or id.
        point: match point(step, "x", "y") {
            Err(_) if id.is_some() || raw_target.is_some() => place,
            given => given?.or(place),
        },
    };
    let need_target = |target: &Target| {
        target
            .is_given()
            .then_some(())
            .ok_or("give the control id, name it as it reads on the screen, or give x and y")
    };
    let direction = || match words("direction").unwrap_or("down") {
        "up" => Ok(Direction::Up),
        "down" => Ok(Direction::Down),
        "left" => Ok(Direction::Left),
        "right" => Ok(Direction::Right),
        other => Err(format!("{other:?} is not a direction")),
    };
    let click = |button, times| Action::Click { button, times };
    if words("window").is_some() && !matches!(action, "select_tab" | "close_tab") {
        return Err("window requires select_tab or close_tab".into());
    }
    let title = || {
        words("text")
            .or_else(|| words("target"))
            .map(str::to_string)
            .ok_or_else(|| format!("{action} needs a title in text"))
    };
    let action = match action {
        "click" => click(Button::Left, 1),
        "double_click" => click(Button::Left, 2),
        "right_click" => click(Button::Right, 1),
        "middle_click" => click(Button::Middle, 1),
        "hover" => Action::Hover,
        "turn_on" => Action::Switch { on: true },
        "turn_off" => Action::Switch { on: false },
        name @ ("type" | "replace_text") => {
            // Spaces alone are valid text, so this field is not trimmed.
            let text = table(step)
                .or_else(|| step.get("text")?.as_str().map(str::to_string))
                .filter(|text| !text.is_empty())
                .ok_or("text or table is missing")?;
            if text.chars().count() > MOST_TEXT_CHARS {
                return Err(format!("text is longer than {MOST_TEXT_CHARS} characters"));
            }
            Action::Type {
                text,
                replace: name == "replace_text",
            }
        }
        "press" => {
            let keys = need("text")?;
            let chords = parse_key_sequence(&keys).map_err(|error| {
                format!("{error}. press takes keys only; text and tables go into a type step")
            })?;
            Action::Press { keys, chords }
        }
        "hold_key" => {
            let keys = need("text")?;
            let mut chords = parse_key_sequence(&keys).map_err(|error| {
                format!("{error}. hold_key takes a single key or chord in text")
            })?;
            let chord = chords
                .drain(..)
                .next()
                .ok_or("hold_key requires a key in text")?;
            let duration_ms = whole("duration_ms").unwrap_or(400).clamp(50, 4_000) as u32;
            Action::HoldKey {
                keys,
                chord,
                duration_ms,
            }
        }
        "scroll" => Action::Scroll {
            direction: direction()?,
            notches: whole("amount").unwrap_or(5).clamp(1, MOST_SCROLL_NOTCHES) as u32,
        },
        "scroll_to" => Action::ScrollTo {
            words: need("text").or_else(|error| target.name.clone().ok_or(error))?,
        },
        "keep_scrolling" => Action::KeepScrolling {
            direction: direction()?,
            speed: whole("amount").unwrap_or(3).clamp(1, 10) as u32,
        },
        "drag" => {
            let (to_prefix_id, to_stripped) =
                words("to").map(split_id_prefix).unwrap_or((None, None));
            let to = Target {
                id: positive_id(step, "to_id").or(to_prefix_id),
                name: to_stripped
                    .map(|s| without_place(&s))
                    .filter(|s| !s.is_empty()),
                point: point(step, "to_x", "to_y")?,
            };
            need_target(&to)?;
            Action::Drag { to }
        }
        "move_path" => {
            let points = parse_waypoints(step)?;
            let hold_button = step
                .get("hold")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                .then(|| parse_button(step))
                .transpose()?;
            let duration_ms = whole("duration_ms").unwrap_or(450).clamp(80, 5_000) as u32;
            Action::MovePath {
                points,
                hold_button,
                duration_ms,
            }
        }
        "move_relative" => {
            let dx = whole("dx").unwrap_or(0).clamp(-2_000, 2_000) as i32;
            let dy = whole("dy").unwrap_or(0).clamp(-2_000, 2_000) as i32;
            if dx == 0 && dy == 0 {
                return Err("move_relative requires non-zero dx or dy".into());
            }
            let hold_button = step
                .get("hold")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                .then(|| parse_button(step))
                .transpose()?;
            let duration_ms = whole("duration_ms").unwrap_or(200).clamp(40, 3_000) as u32;
            Action::MoveRelative {
                dx,
                dy,
                hold_button,
                duration_ms,
            }
        }
        "mouse_down" => Action::MouseDown {
            button: parse_button(step)?,
        },
        "mouse_up" => Action::MouseUp {
            button: parse_button(step)?,
        },
        "open" => Action::Open {
            what: need("text").or_else(|error| target.name.clone().ok_or(error))?,
            also: target.name.clone(),
        },
        "switch_to" => Action::SwitchTo { window: title()? },
        "select_tab" => Action::SelectTab {
            tab: title()?,
            window: words("window").map(str::to_string),
        },
        "close_tab" => Action::CloseTab {
            tab: words("text")
                .or_else(|| words("target"))
                .map(str::to_string),
            window: words("window").map(str::to_string),
        },
        "wait_for" => Action::WaitFor {
            seconds: whole("amount").unwrap_or(8).clamp(1, MOST_WAIT_SECONDS) as u32,
        },
        "read_text" => Action::ReadText {
            words: words("text").map(str::to_string),
        },
        "point_at" => Action::PointAt,
        other => return Err(format!("{other:?} is not an action")),
    };
    if action.needs_target() {
        need_target(&target)?;
    }
    // Its place must not be used when nothing there has its name.
    if is_optional && (target.name.is_some() || target.id.is_some()) {
        target.point = None;
    }
    Ok(Step {
        action,
        target,
        is_optional,
    })
}

pub(in crate::overlay::computer_control) fn positive_id(step: &Value, field: &str) -> Option<u32> {
    let raw = step.get(field)?;
    if let Some(n) = raw.as_u64() {
        return u32::try_from(n).ok().filter(|&v| v > 0);
    }
    if let Some(s) = raw.as_str() {
        return s
            .trim()
            .strip_prefix('#')
            .unwrap_or(s.trim())
            .parse::<u32>()
            .ok()
            .filter(|&v| v > 0);
    }
    None
}

/// Extract a leading `#12` control ID when written inside the `target` string.
pub(in crate::overlay::computer_control) fn split_id_prefix(
    raw: &str,
) -> (Option<u32>, Option<String>) {
    let trimmed = raw.trim();
    if let Some(after) = trimmed.strip_prefix('#') {
        let digits_len = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len > 0
            && (digits_len == after.len() || after.as_bytes()[digits_len].is_ascii_whitespace())
            && let Ok(id) = after[..digits_len].parse::<u32>()
            && id > 0
        {
            let rest = after[digits_len..].trim();
            return (Some(id), (!rest.is_empty()).then(|| rest.to_string()));
        }
    }
    (None, (!trimmed.is_empty()).then(|| trimmed.to_string()))
}

/// Strip trailing coordinate annotations from a control name.
pub(in crate::overlay::computer_control) fn without_place(name: &str) -> String {
    let is_place = |word: &str| {
        word.split_once(',').is_some_and(|(x, y)| {
            [x, y].iter().all(|number| {
                (1..=4).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit())
            })
        })
    };
    let mut name = name.trim();
    while let Some((start, last)) = name.rsplit_once(' ')
        && (is_place(last) || last.starts_with("x=") || last.starts_with("y="))
    {
        name = start.trim_end();
    }
    name.to_string()
}

/// A coordinate pair provided in the name field.
pub(in crate::overlay::computer_control) fn only_a_place(name: &str) -> Option<(f64, f64)> {
    let (x, y) = name.split_once([',', ' '])?;
    let number = |text: &str| {
        let number = text.trim().parse::<u16>().ok().filter(|n| *n <= 1000)?;
        Some(f64::from(number))
    };
    Some((number(x)?, number(y)?))
}

/// The rows of a table the way spreadsheets take them from the clipboard. The
/// model also sends one without any content beside the text it means.
fn table(step: &Value) -> Option<String> {
    let cell = |cell: &Value| {
        let text = match cell {
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        text.replace(['\t', '\r', '\n'], " ")
    };
    let rows: Vec<String> = step
        .get("table")?
        .as_array()?
        .iter()
        .filter_map(Value::as_array)
        .map(|row| row.iter().map(cell).collect::<Vec<_>>().join("\t"))
        .collect();
    let text = rows.join("\n");
    (!text.trim().is_empty()).then_some(text)
}

fn point(step: &Value, x: &str, y: &str) -> Result<Option<(f64, f64)>, String> {
    let number = |field: &str| step.get(field).and_then(Value::as_f64);
    match (number(x), number(y)) {
        // How the model fills in "nowhere".
        (Some(0.0), Some(0.0)) => Ok(None),
        (Some(at_x), Some(at_y)) => {
            let inside = |value: f64| (0.0..=1000.0).contains(&value);
            if inside(at_x) && inside(at_y) {
                Ok(Some((at_x, at_y)))
            } else {
                Err(format!("{x} and {y} go from 0 to 1000"))
            }
        }
        _ => Ok(None),
    }
}

fn parse_button(step: &Value) -> Result<Button, String> {
    match step
        .get("button")
        .and_then(Value::as_str)
        .unwrap_or("left")
        .trim()
    {
        "" | "left" => Ok(Button::Left),
        "right" => Ok(Button::Right),
        "middle" => Ok(Button::Middle),
        other => Err(format!("{other:?} is not a mouse button")),
    }
}

fn parse_waypoints(step: &Value) -> Result<Vec<(f64, f64)>, String> {
    let raw = step
        .get("points")
        .and_then(Value::as_array)
        .ok_or("move_path requires points: array of [x, y] waypoints")?;
    if !(2..=64).contains(&raw.len()) {
        return Err("move_path points must contain between 2 and 64 [x, y] pairs".into());
    }
    raw.iter()
        .map(|item| {
            let pair = item
                .as_array()
                .filter(|p| p.len() == 2)
                .ok_or("each point in move_path must be [x, y]")?;
            let x = pair[0]
                .as_f64()
                .ok_or("point x must be a number in 0..1000")?;
            let y = pair[1]
                .as_f64()
                .ok_or("point y must be a number in 0..1000")?;
            if (0.0..=1000.0).contains(&x) && (0.0..=1000.0).contains(&y) {
                Ok((x, y))
            } else {
                Err("move_path points must stay in 0..1000".into())
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
