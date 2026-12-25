//! Strict JSON response schema for the decoupled Vision+Thinking Action Core.

use serde_json::{Value, json};

use crate::overlay::computer_control::steps;

/// Build the Gemini `responseJsonSchema` for one Action Core planning round.
pub(super) fn schema() -> Value {
    let mut schema = json!({
        "type": "object",
        "required": ["seen", "state", "job"],
        "propertyOrdering": [
            "seen", "state", "say", "job", "verify_after", "tool",
            "app", "steps", "batch", "window", "url", "query", "from", "region",
            "command", "files", "clipboard", "system", "playback", "show"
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
                "description": "False ONLY for deterministic single-step native ops (window, open_url, playback, clipboard write, show, system, scroll, scroll_to, select_tab, close_tab, one key or shortcut) that complete the goal without needing visual verification. True for clicks, typing, read, look, run_command, files, search, clipboard read, or multi-step tasks."
            },
            "tool": {
                "type": "string",
                "description": "Only with state=act, or show together with state=done.",
                "enum": [
                    "do", "batch", "window", "open_url", "read", "look",
                    "run_command", "files", "clipboard", "system",
                    "playback", "show", "search"
                ]
            },
            "app": {
                "type": "string",
                "description": "For tool=do or batch: optional target application for keyboard input."
            },
            "steps": steps::steps_schema(),
            "batch": steps::batch::schema(),
            "window": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": [
                            "list", "focus", "maximize", "minimize", "restore",
                            "snap_left", "snap_right", "close", "move_resize"
                        ]
                    },
                    "title": { "type": "string" },
                    "x": { "type": "integer" },
                    "y": { "type": "integer" },
                    "width": { "type": "integer" },
                    "height": { "type": "integer" }
                }
            },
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
            "command": {
                "type": "object",
                "description": "For tool=run_command: PowerShell command or executable program + args.",
                "properties": {
                    "command": { "type": "string" },
                    "program": { "type": "string" },
                    "args": { "type": "array", "items": { "type": "string" } },
                    "cwd": { "type": "string" },
                    "timeout_seconds": { "type": "integer" }
                }
            },
            "files": {
                "type": "object",
                "description": "For tool=files: direct local UTF-8 file operation.",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "read", "write", "edit", "info", "mkdir", "move", "delete"]
                    },
                    "path": { "type": "string" },
                    "destination": { "type": "string" },
                    "content": { "type": "string" },
                    "append": { "type": "boolean" },
                    "old_text": { "type": "string" },
                    "new_text": { "type": "string" },
                    "replace_all": { "type": "boolean" },
                    "start_line": { "type": "integer" },
                    "max_lines": { "type": "integer" },
                    "filter": { "type": "string", "description": "Only for list: a part of the name, or a pattern with * and ?." }
                }
            },
            "clipboard": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["read", "write"] },
                    "text": { "type": "string" }
                }
            },
            "system": {
                "type": "object",
                "properties": {
                    "request": { "type": "string" },
                    "value": { "type": "integer" },
                    "action_id": { "type": "string" }
                }
            },
            "playback": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "pause", "resume"] },
                    "player": { "type": "string" }
                }
            },
            "show": {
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
            }
        }
    });
    lower_types(&mut schema);
    schema
}

/// Convert uppercase OpenAPI type spellings (`steps_schema()`) to JSON Schema lowercase.
fn lower_types(value: &mut Value) {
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
    fn core_schema_uses_lowercase_json_types_and_all_tools() {
        let s = schema();
        let text = s.to_string();
        assert!(!text.contains("\"STRING\""), "must lowercase steps_schema");
        assert!(!text.contains("\"OBJECT\""), "must lowercase steps_schema");
        let tools = s["properties"]["tool"]["enum"].as_array().unwrap();
        assert_eq!(tools.len(), 13);
    }
}
