//! Pure portable target verification, batch tracking, surprise detection, and diagnostics.

pub mod aim_check;
pub mod aim_meaning;
pub mod batch_check;
pub mod batch_ledger;
pub mod diagnostics;
pub mod surprise;
pub mod titles;

use serde_json::{Value, json};

use crate::types::Trouble;

pub use aim_check::{
    SEEN, TargetCandidate, by_id_agrees, is_one_of_several, is_rejected_target, is_stale_against,
    renamed,
};
pub use aim_meaning::{
    MeaningQuery, could_be, format_meaning_context, judged, means_the_same, same_thing,
};
pub use batch_check::{PassCheckOutcome, PassChecks, PassObservation, ask_pass};
pub use batch_ledger::{Ledger, Turn};
pub use diagnostics::{action_kind, outcome_label, target_shape, trace_step};
pub use surprise::{belongs_to_app, check_unexpected_dialog, goes_to_the_front, is_named_like};
pub use titles::matches_title;

/// Notes about steps that may well have missed what they were meant for.
pub const CHANGED_NOTHING: &str = "changed nothing on the screen";
pub const PLACE_WAS_USED: &str = "so the place you gave was used";

/// What the model is told about a request that ended.
pub fn answer(finished: usize, asked: usize, notes: &[String], trouble: Option<&Trouble>) -> Value {
    let mut answer = json!({ "finished_steps": finished, "of": asked });
    if !notes.is_empty() {
        answer["notes"] = json!(notes);
    }
    match trouble {
        None => answer["status"] = "done".into(),
        Some(Trouble::Problem(code, what)) => {
            answer["status"] = "problem".into();
            answer["code"] = (*code).into();
            answer["problem"] = what.as_str().into();
        }
        Some(Trouble::Stopped(why)) => {
            answer["status"] = "stopped".into();
            answer["because"] = why.reason().into();
            answer["next"] = "Do not continue on your own. Follow what the user says next. If \
                they only added something, finish the rest too."
                .into();
        }
    }
    answer
}

/// Whether every step ran, but perhaps not as it was meant.
pub fn is_doubtful(answer: &Value) -> bool {
    let notes = answer["notes"].as_array().into_iter().flatten();
    notes.filter_map(Value::as_str).any(|note| {
        [CHANGED_NOTHING, PLACE_WAS_USED]
            .iter()
            .any(|doubt| note.contains(doubt))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Stopped;

    #[test]
    fn a_step_that_may_have_missed_is_doubtful() {
        let report = |note: &str| json!({ "status": "done", "notes": [note] });
        assert!(is_doubtful(&report(&format!(
            "the click {CHANGED_NOTHING}"
        ))));
        assert!(!is_doubtful(&report("\"Wrap\" is on now")));
        assert!(!is_doubtful(&json!({ "status": "done" })));
    }

    #[test]
    fn each_ending_tells_the_model_what_to_do_next() {
        let done = answer(2, 2, &[], None);
        assert_eq!(done["status"], "done");
        assert!(done.get("notes").is_none());

        let problem = Trouble::Problem("target_missing", "not found".to_string());
        let problem = answer(1, 2, &["typed".to_string()], Some(&problem));
        assert_eq!(problem["code"], "target_missing");
        assert_eq!(
            (&problem["status"], &problem["problem"]),
            (&json!("problem"), &json!("not found"))
        );

        let stopped = Trouble::Stopped(Stopped::UserSpoke);
        let stopped = answer(0, 3, &[], Some(&stopped));
        assert_eq!(stopped["because"], "the user started speaking");
    }
}
