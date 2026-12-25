//! Response schemas for multi-round `gather` execution.

use serde_json::{Value, json};

use super::gather::Gather;
use crate::overlay::computer_control::steps;

fn schema() -> Value {
    let mut schema = json!({
        "type": "OBJECT",
        "required": ["seen", "state", "job"],
        "propertyOrdering": ["seen", "state", "say", "job", "app", "steps"],
        "properties": {
            "seen": { "type": "STRING" },
            "state": { "type": "STRING", "enum": ["go_on", "finished", "needs_user"] },
            "say": { "type": "STRING" },
            "job": { "type": "STRING" },
            "app": { "type": "STRING", "description": "The app the keys are for" },
            "steps": steps::steps_schema()
        }
    });
    lower_types(&mut schema);
    schema
}

pub(super) fn gather_schema() -> Value {
    let mut schema = schema();
    Gather::extend_schema(&mut schema["properties"]);
    schema["required"] = json!(["seen", "facts", "required_count", "state", "job"]);
    schema["propertyOrdering"] = json!([
        "seen",
        "facts",
        "required_count",
        "proof",
        "format",
        "state",
        "say",
        "job",
        "app",
        "steps"
    ]);
    lower_types(&mut schema);
    schema
}

/// The tools and the answer format spell the same types differently.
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
    fn the_answer_format_has_no_tool_spelling() {
        let schema = gather_schema().to_string();
        assert!(schema.contains("\"array\"") && !schema.contains("\"STRING\""));
    }
}
