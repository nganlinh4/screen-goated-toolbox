//! Prompt builders and strict coordinate/box parsers for the local visual
//! grounder (`Deixis-0.8B` 0..1000 JSON schema).

use serde_json::Value;

use crate::overlay::computer_control::eyes::{Area, Screen};

const CLICK_SCHEMA: &str = "{'anyOf': [{'properties': {'x': {'description': 'X coordinate as integer in [0, 1000]', 'maximum': 1000, 'minimum': 0, 'title': 'X', 'type': 'integer'}, 'y': {'description': 'Y coordinate as integer in [0, 1000]', 'maximum': 1000, 'minimum': 0, 'title': 'Y', 'type': 'integer'}}, 'required': ['x', 'y'], 'title': 'VisualLocalizerOutput', 'type': 'object'}, {'properties': {'not_found': {'const': True, 'title': 'Not Found', 'type': 'boolean'}}, 'required': ['not_found'], 'title': 'NotFound', 'type': 'object'}]}";

const BOX_SCHEMA: &str = "{'anyOf': [{'properties': {'box': {'description': 'Bounding box [x1, y1, x2, y2] as integers in [0, 1000]', 'items': {'maximum': 1000, 'minimum': 0, 'type': 'integer'}, 'maxItems': 4, 'minItems': 4, 'title': 'Box', 'type': 'array'}}, 'required': ['box'], 'title': 'VisualBoxOutput', 'type': 'object'}, {'properties': {'not_found': {'const': True, 'title': 'Not Found', 'type': 'boolean'}}, 'required': ['not_found'], 'title': 'NotFound', 'type': 'object'}]}";

/// Build the exact character-for-character click grounding prompt.
pub(super) fn click_prompt(target: &str) -> String {
    format!(
        "Localize an element on the GUI image according to the provided target and output a click position.\n\
         * You must output a valid JSON following the format: {CLICK_SCHEMA}\n\
         * If the target is not visible on the screen, output {{\"not_found\": true}} instead.\n\
         Your target is:\n{}",
        target.trim()
    )
}

/// Build the exact character-for-character bounding-box grounding prompt.
pub(super) fn box_prompt(target: &str) -> String {
    format!(
        "Localize an element on the GUI image according to the provided target and output its bounding box.\n\
         * You must output a valid JSON following the format: {BOX_SCHEMA}\n\
         * If the target is not visible on the screen, output {{\"not_found\": true}} instead.\n\
         Your target is:\n{}",
        target.trim()
    )
}

/// Parse a `{"x": int, "y": int}` (or fallback `[x, y]`) response into physical
/// screen pixels on `screen`. Returns `None` on `{"not_found": true}` or
/// malformed output.
pub(super) fn parse_point(raw: &str, screen: Screen) -> Option<(i32, i32)> {
    let cleaned = strip_thinking_and_fences(raw);
    if let Some(obj) = first_json_object(&cleaned) {
        if obj.get("not_found").and_then(Value::as_bool) == Some(true) {
            return None;
        }
        if let (Some(x), Some(y)) = (num_field(&obj, "x"), num_field(&obj, "y"))
            && in_model_range(x, y)
        {
            return Some(screen.to_pixels(x, y));
        }
        if let Some([x1, y1, x2, y2]) = box_array(&obj) {
            return Some(screen.to_pixels((x1 + x2) / 2.0, (y1 + y2) / 2.0));
        }
    }
    None
}

/// Parse a `{"box": [x1, y1, x2, y2]}` response into a physical screen `Area`.
/// Returns `None` on `{"not_found": true}` or malformed/empty boxes.
pub(super) fn parse_box(raw: &str, screen: Screen) -> Option<Area> {
    let cleaned = strip_thinking_and_fences(raw);
    let obj = first_json_object(&cleaned)?;
    if obj.get("not_found").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    if let Some([x1, y1, x2, y2]) = box_array(&obj) {
        let (left, top) = screen.to_pixels(x1.min(x2), y1.min(y2));
        let (right, bottom) = screen.to_pixels(x1.max(x2), y1.max(y2));
        let area = Area {
            left,
            top,
            width: (right - left).max(8),
            height: (bottom - top).max(8),
        }
        .clipped_to(screen.area);
        return (!area.is_empty()).then_some(area);
    }
    if let (Some(x), Some(y)) = (num_field(&obj, "x"), num_field(&obj, "y"))
        && in_model_range(x, y)
    {
        return Some(Area::around(screen.to_pixels(x, y)).clipped_to(screen.area));
    }
    None
}

fn strip_thinking_and_fences(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    while let (Some(start), Some(end)) = (text.find("<think>"), text.find("</think>")) {
        if end > start {
            text.replace_range(start..end + "</think>".len(), "");
        } else {
            break;
        }
    }
    text.replace("```json", "").replace("```", "")
}

fn first_json_object(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let mut stream = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
    stream.next()?.ok().filter(Value::is_object)
}

fn num_field(obj: &Value, key: &str) -> Option<f64> {
    obj.get(key)?.as_f64()
}

fn box_array(obj: &Value) -> Option<[f64; 4]> {
    let arr = obj
        .get("box")
        .or_else(|| obj.get("bbox"))
        .and_then(Value::as_array)?;
    if arr.len() != 4 {
        return None;
    }
    let vals = [
        arr[0].as_f64()?,
        arr[1].as_f64()?,
        arr[2].as_f64()?,
        arr[3].as_f64()?,
    ];
    (in_model_range(vals[0], vals[1]) && in_model_range(vals[2], vals[3])).then_some(vals)
}

fn in_model_range(x: f64, y: f64) -> bool {
    (0.0..=1000.0).contains(&x) && (0.0..=1000.0).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Screen = Screen {
        area: Area {
            left: 0,
            top: 0,
            width: 2560,
            height: 1080,
        },
        number: 1,
        count: 1,
    };

    #[test]
    fn parses_point_and_rejects_not_found() {
        assert_eq!(
            parse_point(r#"{"x": 500, "y": 250}"#, WIDE),
            Some((1280, 270))
        );
        assert_eq!(
            parse_point("```json\n{\"x\": 1000, \"y\": 1000}\n```", WIDE),
            Some((2559, 1079))
        );
        assert_eq!(parse_point(r#"{"not_found": true}"#, WIDE), None);
        assert_eq!(parse_point(r#"{"x": -1, "y": 50}"#, WIDE), None);
    }

    #[test]
    fn parses_bounding_box_on_wide_screen() {
        let area = parse_box(r#"{"box": [434, 495, 517, 533]}"#, WIDE).unwrap();
        assert_eq!(area.left, 1111);
        assert_eq!(area.top, 535);
        assert_eq!(area.width, 213);
        assert_eq!(area.height, 41);
        assert_eq!(parse_box(r#"{"not_found": true}"#, WIDE), None);
    }

    #[test]
    fn prompts_embed_trimmed_target_verbatim() {
        let p = click_prompt("  close dialog  ");
        assert!(p.contains("VisualLocalizerOutput"));
        assert!(p.ends_with("Your target is:\nclose dialog"));
        let b = box_prompt("search field");
        assert!(b.contains("VisualBoxOutput"));
        assert!(b.ends_with("Your target is:\nsearch field"));
    }
}
