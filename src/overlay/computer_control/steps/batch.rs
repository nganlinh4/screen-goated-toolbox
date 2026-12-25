//! The same steps for many things: planned once, run once for each of them.
//! Nothing runs unless every pass is valid.

use serde_json::{Value, json};

use super::{Step, Target, described, parse, steps_schema};
use crate::overlay::computer_control::eyes::{Which, plain};

/// Stands for the control of the pass.
pub(in crate::overlay::computer_control) const IT: &str = "{it}";
const MOST_PASSES: usize = 200;
/// A list on a page can go on for ever.
const USUAL_PASSES: usize = 100;
const MOST_LABEL_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct Batch {
    /// The app the keys are meant for.
    pub app: Option<String>,
    pub passes: Passes,
    /// What the screen shows when a pass has worked.
    pub after_each: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay::computer_control) enum Passes {
    /// The cells of each row are filled in already.
    Rows(Vec<Pass>),
    /// The controls are looked up while it runs.
    Every {
        which: Which,
        steps: Vec<Step>,
        most: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct Pass {
    pub label: String,
    pub steps: Vec<Step>,
}

impl Batch {
    /// `args` as in [`schema`].
    pub(in crate::overlay::computer_control) fn read(
        args: &Value,
        app: &Value,
    ) -> Result<Self, String> {
        let text = |value: &Value| {
            let text = value.as_str().unwrap_or_default().trim();
            (!text.is_empty()).then(|| text.to_string())
        };
        let rows = args["rows"].as_array().filter(|rows| !rows.is_empty());
        let most = args["most"].as_u64().map(|most| most.max(1) as usize);
        let passes = match rows {
            Some(rows) => Passes::Rows(filled(&args["steps"], rows, most)?),
            None => {
                let field = |name: &str| text(&args["every"][name]).filter(|it| it != "*");
                let which = Which {
                    name: field("name"),
                    kind: field("kind"),
                    within: field("within"),
                };
                if which.name.is_none() && which.kind.is_none() {
                    return Err("give every (with name and kind) or rows".into());
                }
                Passes::Every {
                    steps: about_it(parse(args)?.steps, which.name.as_deref())?,
                    which,
                    most: most.unwrap_or(USUAL_PASSES).min(MOST_PASSES),
                }
            }
        };
        Ok(Self {
            app: text(app),
            passes,
            after_each: text(&args["after_each"]).unwrap_or_default(),
        })
    }

    pub(in crate::overlay::computer_control) fn describe(&self) -> String {
        match &self.passes {
            Passes::Rows(passes) => format!(
                "batch of {} passes, the first for {:?}: {}",
                passes.len(),
                passes[0].label,
                described(&passes[0].steps)
            ),
            Passes::Every { which, steps, most } => format!(
                "batch for every {}, {most} at most: {}",
                called(which),
                described(steps)
            ),
        }
    }
}

/// In words, for reports.
pub(in crate::overlay::computer_control) fn called(which: &Which) -> String {
    let mut words = which.kind.clone().unwrap_or("control".to_string());
    if let Some(name) = &which.name {
        words.push_str(&format!(" {name:?}"));
    }
    if let Some(within) = &which.within {
        words.push_str(&format!(" within {within:?}"));
    }
    words
}

fn filled(steps: &Value, rows: &[Value], most: Option<usize>) -> Result<Vec<Pass>, String> {
    if !steps.to_string().contains("{1}") {
        return Err("no step uses the rows; write {1}, {2} where their cells belong".into());
    }
    if rows.len() > MOST_PASSES {
        return Err(format!("too many rows; send at most {MOST_PASSES} at once"));
    }
    rows.iter()
        .take(most.unwrap_or(MOST_PASSES))
        .enumerate()
        .map(|(at, row)| {
            let cells: Vec<String> = match row {
                Value::Array(cells) => cells.iter().map(cell).collect(),
                single => vec![cell(single)],
            };
            let wrong = |problem: String| format!("row {}: {problem}", at + 1);
            let steps = with_cells(steps, &cells).map_err(wrong)?;
            Ok(Pass {
                label: cells.join(", ").chars().take(MOST_LABEL_CHARS).collect(),
                steps: named_only(parse(&json!({ "steps": steps })).map_err(wrong)?.steps),
            })
        })
        .collect()
}

fn cell(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn with_cells(value: &Value, cells: &[String]) -> Result<Value, String> {
    Ok(match value {
        Value::String(text) => Value::String(with_cells_in(text, cells)?),
        Value::Array(items) => {
            let items: Result<Vec<Value>, String> =
                items.iter().map(|item| with_cells(item, cells)).collect();
            Value::Array(items?)
        }
        Value::Object(fields) => {
            let mut all = serde_json::Map::new();
            for (name, field) in fields {
                all.insert(name.clone(), with_cells(field, cells)?);
            }
            Value::Object(all)
        }
        other => other.clone(),
    })
}

/// In one go, so that a cell may hold braces itself.
fn with_cells_in(text: &str, cells: &[String]) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let number = rest
            .find('}')
            .and_then(|end| Some((end, rest[1..end].parse::<usize>().ok()?)));
        match number {
            Some((end, number)) => {
                let cell = number.checked_sub(1).and_then(|at| cells.get(at));
                out.push_str(cell.ok_or_else(|| format!("there is no cell {{{number}}}"))?);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// Numbers and places are those of the picture before the first pass.
fn named_only(mut steps: Vec<Step>) -> Vec<Step> {
    for target in steps.iter_mut().map(|step| &mut step.target) {
        if target.name.is_some() {
            target.id = None;
        }
    }
    steps
}

/// The model often writes the name again instead of `{it}`.
fn about_it(steps: Vec<Step>, name: Option<&str>) -> Result<Vec<Step>, String> {
    let is_it = |target: &Target| {
        let called = target.name.as_deref();
        called.is_some_and(|called| {
            called.contains(IT) || name.is_some_and(|name| plain(name) == plain(called))
        })
    };
    let mut steps = named_only(steps);
    let mut is_used = false;
    for target in steps.iter_mut().map(|step| &mut step.target) {
        if is_it(target) {
            is_used = true;
            *target = Target {
                name: Some(IT.to_string()),
                ..Target::default()
            };
        }
    }
    is_used
        .then_some(steps)
        .ok_or_else(|| format!("no step works on the control of the pass; target it as {IT}"))
}

pub(in crate::overlay::computer_control) fn schema() -> Value {
    let mut steps = steps_schema();
    steps["description"] = "The steps of ONE pass, in order, from the state the screen is in now \
        to where the next pass can begin. target {it} is the control of the pass, {1} {2} are the \
        cells of the row."
        .into();
    let text = |description: &str| json!({ "type": "STRING", "description": description });
    json!({
        "type": "OBJECT",
        "description": "For tool=batch: the same steps for several things. Give either every or rows.",
        "required": ["steps", "after_each"],
        "propertyOrdering": ["every", "rows", "steps", "after_each", "most"],
        "properties": {
            "every": {
                "type": "OBJECT",
                "description": "One pass for every control like this, from the present place downwards, scrolling on by itself.",
                "required": ["name", "kind"],
                "properties": {
                    "name": text("the name they share in the screen notes, such as Archive; * only when each has a name of its own and all of them are meant"),
                    "kind": text("its kind in the screen notes, such as button, link or row"),
                    "within": text("only in entries whose name has these words")
                }
            },
            "rows": {
                "type": "ARRAY",
                "items": { "type": "ARRAY", "items": { "type": "STRING" } },
                "description": "One pass for each row of cells."
            },
            "steps": steps,
            "after_each": text("One statement about what is plain to see on the screen when a pass has worked."),
            "most": { "type": "INTEGER", "description": "the most passes, when the user wants only so many" }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::steps::Action;

    fn read(args: Value) -> Result<Batch, String> {
        Batch::read(&args, &Value::Null)
    }

    #[test]
    fn each_row_becomes_a_pass_with_its_own_cells() {
        let batch = read(json!({
            "rows": [["Ada", "{2} and 7"], ["Bo", 12]],
            "steps": [
                { "action": "type", "target": "Name", "id": 4, "text": "{1}" },
                { "action": "type", "target": "Note", "text": "for {1}: {2}" }
            ],
            "after_each": "It is saved."
        }))
        .unwrap();
        let Passes::Rows(passes) = &batch.passes else {
            panic!("rows were given");
        };
        let texts: Vec<&str> = passes
            .iter()
            .flat_map(|pass| &pass.steps)
            .filter_map(|step| match &step.action {
                Action::Type { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Ada", "for Ada: {2} and 7", "Bo", "for Bo: 12"]);
        assert_eq!(passes[0].steps[0].target.id, None);
        assert!(batch.describe().starts_with("batch of 2 passes"));
    }

    #[test]
    fn rows_that_nobody_uses_or_that_lack_a_cell_run_nothing() {
        let step = |text: &str| json!([{ "action": "type", "text": text }]);
        let unused = read(json!({ "rows": [["a"]], "steps": step("b") }));
        assert!(unused.unwrap_err().contains("{1}"));
        let short = read(json!({ "rows": [["a", "b"], ["c"]], "steps": step("{1}{2}") }));
        assert_eq!(short.unwrap_err(), "row 2: there is no cell {2}");
        let bad = read(json!({ "rows": [["a"]], "steps": [{ "action": "fly", "text": "{1}" }] }));
        assert!(bad.unwrap_err().starts_with("row 1: step 1"));
    }

    #[test]
    fn the_control_of_the_pass_is_known_under_its_name_too() {
        let every = |target: &str| {
            read(json!({
                "every": { "name": "Drop", "kind": "button", "within": "North" },
                "steps": [
                    { "action": "click", "target": target, "x": 700, "y": 20 },
                    { "action": "click", "target": "Yes", "optional": true }
                ],
                "most": 5
            }))
        };
        for target in ["{it}", "drop"] {
            let batch = every(target).unwrap();
            let Passes::Every { steps, most, .. } = &batch.passes else {
                panic!("every was given");
            };
            let names: Vec<_> = steps.iter().map(|it| it.target.name.as_deref()).collect();
            assert_eq!((names, *most), (vec![Some(IT), Some("Yes")], 5));
            assert_eq!(steps[0].target.point, None);
            assert!(steps[1].is_optional && !steps[0].is_optional);
            assert!(
                batch
                    .describe()
                    .contains("every button \"Drop\" within \"North\", 5 at most")
            );
        }
        assert!(every("Keep").unwrap_err().contains(IT));
        assert!(read(json!({ "steps": [{ "action": "click", "target": IT }] })).is_err());
    }
}
