//! What nobody planned for: a message comes up, or keys would go to the wrong
//! app. The steps after it were thought out without knowing about it.

use std::time::Duration;

use crate::diary;
use crate::eyes_shared::{likeness, plain};
use crate::judge::{Evidence, Judge};
use crate::key::is_system_chord;
use crate::steps::{Action, Step};
use crate::types::{Trouble, WindowSummary};

/// Measured on 24 windows: the right app scored 0.41 or more, another one 0.03
/// at most.
const GOES_THERE: &str = "Would keys pressed now go to the app the assistant means? A dialog of that \
    app or a page opened in it counts. Another app is no.";
const GOES_THERE_FROM: f64 = 0.2;
const ANSWER_WITHIN: Duration = Duration::from_millis(1500);

/// Stop when a message came up that `next` does not deal with.
pub fn check_unexpected_dialog(
    alert_text: &str,
    alert_buttons: &[String],
    next: Option<&Step>,
) -> Result<(), Trouble> {
    let is_expected = next
        .and_then(|step| step.target.name.as_deref())
        .is_some_and(|name| {
            let wanted = plain(name);
            alert_buttons
                .iter()
                .map(String::as_str)
                .chain(std::iter::once(alert_text))
                .any(|text| likeness(&wanted, &plain(text)) > 0.0)
        });
    if is_expected {
        return Ok(());
    }
    Err(Trouble::Problem(
        "unexpected_dialog",
        format!(
            "a message came up: {alert_text:?}. Nothing after that was done. Decide what the user \
             would want, answer it, then go on"
        ),
    ))
}

/// Match the program name as a complete word in the application name.
pub fn is_named_like(program: &str, app: &str) -> bool {
    let (program, app) = (plain(program), plain(app));
    !program.is_empty() && app.split(' ').any(|word| word == program)
}

/// Whether the step presses keys without saying where.
pub fn goes_to_the_front(step: &Step) -> bool {
    let has_no_place = !step.target.is_given();
    has_no_place
        && match &step.action {
            Action::Type { .. } => true,
            Action::Press { chords, .. } => !chords.iter().any(|chord| is_system_chord(chord)),
            Action::HoldKey { chord, .. } => !is_system_chord(chord),
            _ => false,
        }
}

/// Keys go to whatever is in front, so that has to be the app they are for.
pub fn belongs_to_app(judge: &Judge, window: &WindowSummary, app: &str) -> bool {
    let stem = program_stem(&window.program);
    if is_named_like(stem, app) {
        return true;
    }
    let situation = format!(
        "The assistant wants to type in {app:?}. The window in front is {:?} of the program \
         {stem:?}.",
        window.title
    );
    match judge.ask(
        Evidence::default().text(&situation),
        [GOES_THERE],
        ANSWER_WITHIN,
    ) {
        Ok([goes_there]) => {
            diary::note("  app", || {
                format!("{goes_there:.2} {app:?} and {:?}", window.title)
            });
            goes_there >= GOES_THERE_FROM
        }
        Err(_) => true,
    }
}

fn program_stem(program: &str) -> &str {
    let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
    base.rsplit_once('.').map_or(base, |(stem, _)| stem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::parse;
    use serde_json::json;

    #[test]
    fn a_program_is_known_by_a_word_of_its_name() {
        assert!(is_named_like("EXCEL", "Microsoft Excel"));
        assert!(!is_named_like("msedge", "Excel"));
        assert!(!is_named_like("", ""));
        assert_eq!(program_stem(r"C:\Apps\editor.exe"), "editor");
        assert_eq!(program_stem("org.example.app"), "org.example");
    }

    #[test]
    fn only_loose_keys_need_the_right_app() {
        let steps = parse(&json!({ "steps": [
            { "action": "press", "text": "ctrl+s" },
            { "action": "type", "text": "a" },
            { "action": "type", "text": "a", "target": "Name" },
            { "action": "press", "text": "win+r" },
            { "action": "press", "text": "alt+tab" },
            { "action": "hold_key", "text": "down" },
            { "action": "click", "target": "Save" }
        ]}))
        .unwrap()
        .steps;
        let loose: Vec<bool> = steps.iter().map(goes_to_the_front).collect();
        assert_eq!(loose, [true, true, false, false, false, true, false]);
    }

    #[test]
    fn dialog_check_allows_expected_button_and_blocks_surprise() {
        let step = parse(&json!({ "steps": [{ "action": "click", "target": "Retry" }] }))
            .unwrap()
            .steps
            .remove(0);
        let buttons = vec!["Retry".to_string(), "Cancel".to_string()];
        assert!(check_unexpected_dialog("Connection failed", &buttons, Some(&step)).is_ok());
        assert!(check_unexpected_dialog("Connection failed", &buttons, None).is_err());
    }
}
