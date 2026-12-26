//! Response schemas for multi-round `gather` execution.

use serde_json::{Value, json};

use super::core_schema::lower_types;
use super::gather::Gather;
use crate::steps;

/// The tools and the answer format spell the same types differently.
fn base_schema() -> Value {
    let mut schema = json!({
        "type": "OBJECT",
        "required": ["seen", "state", "job"],
        "propertyOrdering": ["seen", "state", "say", "job", "app", "steps"],
        "properties": {
            "seen": { "type": "STRING" },
            "state": { "type": "STRING", "enum": ["go_on", "finished", "needs_user"] },
            "say": { "type": "STRING" },
            "job": { "type": "STRING" },
            "app": { "type": "STRING", "description": "Target app for keys" },
            "steps": steps::steps_schema()
        }
    });
    lower_types(&mut schema);
    schema
}

pub(crate) fn gather_schema() -> Value {
    let mut schema = base_schema();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_format_has_no_tool_spelling() {
        let s = gather_schema().to_string();
        assert!(s.contains("\"array\"") && !s.contains("\"STRING\""));
    }
}
