//! Strict JSON response schema for the decoupled Vision+Thinking Action Core.

use serde_json::{Value, json};

use crate::steps;

/// Build the Gemini `responseJsonSchema` for one Action Core planning round.
pub fn schema() -> Value {
    let mut schema = json!({
        "type": "object",
        "required": ["seen", "state", "job"],
        "propertyOrdering": [
            "seen", "state", "say", "job", "verify_after", "tool",
            "program", "app", "steps", "batch", "url", "query", "from", "region",
            "system", "playback", "show"
        ],
        "properties": {
            "seen": {
                "type": "string",
                "description": "Concise visual observation of the screen and verification of any prior step or red crosshair landing position."
            },
            "state": {
                "type": "string",
                "enum": ["act", "done", "needs_user"]
            },
            "say": {
                "type": "string",
                "description": "Concise verified result in the user's language when state=done, or the exact blocker/question when state=needs_user."
            },
            "job": {
                "type": "string",
                "description": "Two to four words describing this action in the user's language, shown under the orb."
            },
            "verify_after": {
                "type": "boolean",
                "description": "False ONLY for deterministic single-step native ops (open_url, playback, show, system, scroll, scroll_to, select_tab, close_tab, one key or shortcut) that complete the goal without needing visual verification. True for programs, clicks, typing, read, look, search, or multi-step tasks."
            },
            "tool": {
                "type": "string",
                "description": "Only with state=act, or show together with state=done.",
                "enum": [
                    "run_program", "do", "batch", "open_url", "read", "look",
                    "system", "playback", "show", "search"
                ]
            },
            "program": {
                "type": "object",
                "description": "For tool=run_program.",
                "required": ["purpose", "code"],
                "propertyOrdering": ["purpose", "code", "timeout_seconds"],
                "properties": {
                    "purpose": {
                        "type": "string",
                        "description": "One short sentence: what this program does and how its output proves it."
                    },
                    "code": { "type": "string", "description": "The host program or script (see PROGRAMS)." },
                    "timeout_seconds": {
                        "type": "integer",
                        "description": "Only when it may take longer than 60 seconds; 600 at most."
                    }
                }
            },
            "app": {
                "type": "string",
                "description": "For tool=do or batch: optional target application for keyboard input."
            },
            "steps": steps::steps_schema(),
            "batch": steps::batch::schema(),
            "url": {
                "type": "string",
                "description": "For tool=open_url: exact http or https URL to open in a new tab."
            },
            "query": {
                "type": "string",
                "description": "For tool=read (optional: words that are written there, never a description of them) or tool=search (required web search query)."
            },
            "from": {
                "type": "integer",
                "description": "For tool=read: the character to go on from in a page text that goes on."
            },
            "region": {
                "type": "object",
                "description": "For tool=look: optional monitor number and zoom crop bounds in full-screen 0..1000 coords.",
                "properties": {
                    "screen": { "type": "integer" },
                    "left": { "type": "integer" },
                    "top": { "type": "integer" },
                    "right": { "type": "integer" },
                    "bottom": { "type": "integer" }
                }
            },
            "system": system_schema(),
            "playback": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "pause", "resume"] },
                    "player": { "type": "string" }
                }
            },
            "show": show_schema()
        }
    });
    lower_types(&mut schema);
    schema
}

pub(super) const GUI_TOOLS: &[&str] = &["do", "batch", "read", "look"];

pub(super) fn for_session(gui_only: bool) -> Value {
    let mut schema = schema();
    if gui_only {
        let removed = ["program", "url", "system", "playback", "show"];
        schema["propertyOrdering"]
            .as_array_mut()
            .unwrap()
            .retain(|v| v.as_str().is_some_and(|s| !removed.contains(&s)));
        let props = &mut schema["properties"];
        for name in removed {
            props.as_object_mut().unwrap().remove(name);
        }
        props["tool"]["enum"] = json!(GUI_TOOLS);
        props["tool"]["description"] = json!("GUI action or observation for state=act.");
        props["query"]["description"] = json!("Optional text to locate with read.");
        props["verify_after"]["description"] =
            json!("Verify the requested effect in the interface.");
        for path in ["/steps", "/batch/properties/steps"] {
            props.pointer_mut(path).unwrap()["items"]["properties"]["action"]["enum"]
                .as_array_mut()
                .unwrap()
                .retain(|a| a != "open");
        }
    }
    schema
}

fn system_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "request": { "type": "string" },
            "value": { "type": "integer" },
            "action_id": { "type": "string" },
            "text": { "type": "string" },
            "path": { "type": "string" },
            "kind": { "type": "string" },
            "extensions": { "type": "array", "items": { "type": "string" } },
            "sort_by": { "type": "string" },
            "descending": { "type": "boolean" },
            "limit": { "type": "integer" },
            "expected_sha256": { "type": "string" },
            "replacements": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["old_text", "new_text"],
                    "properties": {
                        "old_text": { "type": "string" },
                        "new_text": { "type": "string" },
                        "expected_count": { "type": "integer" }
                    }
                }
            },
            "artifact_id": { "type": "string" },
            "overwrite": { "type": "boolean" },
            "direction": { "type": "string", "enum": ["back", "forward"] },
            "code": { "type": "string" },
            "accept": { "type": "boolean" },
            "prompt_text": { "type": "string" },
            "selector": { "type": "string" },
            "timeout_ms": { "type": "integer" },
            "name": { "type": "string" },
            "package": { "type": "string" },
            "section": { "type": "string" },
            "target": { "type": "string" }
        }
    })
}

fn show_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "clear": { "type": "string" },
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["id", "kind", "box_2d"],
                    "properties": {
                        "id": { "type": "string" },
                        "box_2d": {
                            "type": "array",
                            "items": { "type": "integer" },
                            "description": "[top, left, bottom, right] in 0..1000: the outer edges of the whole thing the mark is about, or the place of a note or sketch. Empty only for a line, pen or timer."
                        },
                        "kind": {
                            "type": "string",
                            "enum": [
                                "note", "ring", "box", "arrow", "underline",
                                "highlight", "cross", "dot", "line", "pen",
                                "spotlight", "sketch", "timer", "choices"
                            ]
                        },
                        "control_id": { "type": "integer" },
                        "target": { "type": "string", "description": "What the mark is about, by its name or look. Never what is written on it." },
                        "text": { "type": "string", "description": "Words to write beside the mark or in the note." },
                        "size": { "type": "string", "enum": ["small", "normal", "big", "huge"] },
                        "color": { "type": "string" },
                        "idea": { "type": "string" },
                        "points": { "type": "string" },
                        "options": { "type": "array", "items": { "type": "string" } },
                        "seconds": { "type": "integer" },
                        "x": { "type": "integer", "description": "Only for a line: where it ends, 0..1000." },
                        "y": { "type": "integer" },
                        "from_x": { "type": "integer", "description": "Where a line or an arrow starts, 0..1000." },
                        "from_y": { "type": "integer" }
                    }
                }
            }
        }
    })
}

pub(crate) fn lower_types(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                match field {
                    Value::String(kind) if name == "type" => *kind = kind.to_lowercase(),
                    field => lower_types(field),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(lower_types),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_schema_omits_non_gui_tools_and_launches_including_batch_steps() {
        let schema = for_session(true);
        let props = &schema["properties"];
        assert_eq!(props["tool"]["enum"], json!(GUI_TOOLS));
        assert!(props.get("program").is_none());
        assert!(
            !schema["propertyOrdering"]
                .as_array()
                .unwrap()
                .contains(&json!("program"))
        );
        for steps in [&props["steps"], &props["batch"]["properties"]["steps"]] {
            let actions = steps["items"]["properties"]["action"]["enum"]
                .as_array()
                .unwrap();
            assert!(actions.contains(&json!("switch_to")));
            assert!(!actions.contains(&json!("open")));
        }
    }

    #[test]
    fn core_schema_uses_lowercase_json_types_and_all_tools() {
        let s = schema();
        let text = s.to_string();
        assert!(!text.contains("\"STRING\""), "must lowercase steps_schema");
        assert!(!text.contains("\"OBJECT\""), "must lowercase steps_schema");
        let tools = s["properties"]["tool"]["enum"].as_array().unwrap();
        assert_eq!(tools.len(), 10);
    }

    /// The service answers "not found" when the order names a missing field.
    #[test]
    fn the_order_names_every_field_and_no_other() {
        fn check(value: &Value) {
            if let Some(order) = value["propertyOrdering"].as_array() {
                let mut order: Vec<&str> = order.iter().filter_map(Value::as_str).collect();
                let mut fields: Vec<&str> = value["properties"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(String::as_str)
                    .collect();
                order.sort_unstable();
                fields.sort_unstable();
                assert_eq!(order, fields);
            }
            match value {
                Value::Object(all) => all.values().for_each(check),
                Value::Array(all) => all.iter().for_each(check),
                _ => {}
            }
        }
        check(&schema());
    }
}
