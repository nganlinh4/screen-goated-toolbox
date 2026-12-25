//! What nobody planned for: a message comes up, or keys would go to the wrong
//! app. The steps after it were thought out without knowing about it.

use std::path::Path;
use std::time::{Duration, Instant};

use super::{LOOK_AGAIN, Run, Trouble};
use crate::overlay::computer_control::diary;
use crate::overlay::computer_control::eyes::{Window, front, plain};
use crate::overlay::computer_control::hands::keys::is_for_windows;
use crate::overlay::computer_control::judge::Evidence;
use crate::overlay::computer_control::steps::{Action, Step};

/// Measured on 24 windows: the right app scored 0.41 or more, another one 0.03
/// at most.
const GOES_THERE: &str = "Would keys pressed now go to the app the assistant means? A dialog of that \
    app or a page opened in it counts. Another app is no.";
const GOES_THERE_FROM: f64 = 0.2;
const ANSWER_WITHIN: Duration = Duration::from_millis(1500);
/// The right window may still be on its way to the front.
const COMES_WITHIN: Duration = Duration::from_millis(1500);

impl Run<'_> {
    /// Stop when a message came up that `next` does not deal with.
    pub(super) fn no_surprise(&mut self, next: Option<&Step>) -> Result<(), Trouble> {
        let now = front();
        let is_new = match (&now, &self.in_front) {
            (Some(now), Some(before)) => !now.is_same(before),
            (now, _) => now.is_some(),
        };
        self.in_front = now;
        let Some(alert) = is_new.then(|| self.eyes.alert(self.screen)).flatten() else {
            return Ok(());
        };
        let is_expected = next
            .and_then(|step| step.target.name.as_deref())
            .is_some_and(|name| alert.has(name));
        if is_expected {
            return Ok(());
        }
        Err(Trouble::Problem(
            "unexpected_dialog",
            format!(
                "a message came up: {:?}. Nothing after that was done. Decide what the user would \
             want, answer it, then go on",
                alert.text
            ),
        ))
    }

    /// Keys go to whatever is in front, so that has to be the app they are for.
    pub(super) fn is_right_app(&mut self, step: &Step) -> Result<(), Trouble> {
        let Some(app) = self.app.filter(|_| goes_to_the_front(step)) else {
            return Ok(());
        };
        let started = Instant::now();
        loop {
            let Some(window) = front() else {
                return Ok(());
            };
            let is_known = self
                .right_window
                .as_ref()
                .is_some_and(|known| known.is_same(&window));
            if is_known || self.belongs_to(&window, app) {
                self.right_window = Some(window);
                return Ok(());
            }
            while front().is_some_and(|now| now.is_same(&window)) {
                if started.elapsed() >= COMES_WITHIN {
                    return Err(Trouble::Problem(
                        "wrong_app",
                        format!(
                            "no key was pressed: {:?} is in front, not {app}. Bring {app} to the \
                         front first",
                            window.title
                        ),
                    ));
                }
                self.reins().pause(LOOK_AGAIN)?;
            }
        }
    }

    fn belongs_to(&self, window: &Window, app: &str) -> bool {
        let program = window.program().unwrap_or_default();
        let program = Path::new(&program).file_stem().unwrap_or_default();
        let program = program.to_string_lossy();
        if is_named_like(&program, app) {
            return true;
        }
        let situation = format!(
            "The assistant wants to type in {app:?}. The window in front is {:?} of the program \
             {program:?}.",
            window.title
        );
        let judge = &self.worker.judge;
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
            Err(error) => {
                crate::log_info!("[Control] could not check the app: {error:#}");
                true
            }
        }
    }
}

/// Match the program name as a complete word in the application name.
fn is_named_like(program: &str, app: &str) -> bool {
    let (program, app) = (plain(program), plain(app));
    !program.is_empty() && app.split(' ').any(|word| word == program)
}

/// Whether the step presses keys without saying where.
fn goes_to_the_front(step: &Step) -> bool {
    let has_no_place = !step.target.is_given();
    has_no_place
        && match &step.action {
            Action::Type { .. } => true,
            Action::Press { chords, .. } => !chords.iter().any(|chord| is_for_windows(chord)),
            Action::HoldKey { chord, .. } => !is_for_windows(chord),
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::steps::parse;
    use serde_json::json;

    #[test]
    fn a_program_is_known_by_a_word_of_its_name() {
        assert!(is_named_like("EXCEL", "Microsoft Excel"));
        assert!(!is_named_like("msedge", "Excel"));
        assert!(!is_named_like("", ""));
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
}
