//! How it can be known what a step did.

use crate::overlay::computer_control::hands::Work;
use crate::overlay::computer_control::steps::{Action, Plan};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Proof {
    /// The hands check the effect themselves before they report.
    Report,
    /// The picture has to change.
    Change,
    /// Keys cannot miss. When the core expects nothing to look at, a change is
    /// enough.
    Keys,
    /// It printed what came of it. Whether that is all that the user wants is for
    /// the judge to say.
    Output,
    /// Only a look at the screen tells whether it was the right thing.
    Look,
}

impl Proof {
    pub(super) fn of(work: &Work) -> Self {
        match work {
            Work::Steps(plan) => Self::of_steps(plan),
            Work::Playback(_) | Work::Native(_) => Self::Report,
            Work::Program(_) => Self::Output,
            _ => Self::Look,
        }
    }

    fn of_steps(plan: &Plan) -> Self {
        let [step] = plan.steps.as_slice() else {
            return Self::Look;
        };
        match step.action {
            Action::Scroll { .. } => Self::Change,
            Action::Press { .. } if !step.target.is_given() => Self::Keys,
            Action::SelectTab { .. }
            | Action::CloseTab { .. }
            | Action::SwitchTo { .. }
            | Action::Open { .. }
            | Action::ScrollTo { .. }
            | Action::PointAt => Self::Report,
            _ => Self::Look,
        }
    }

    /// Whether the report alone may end the task.
    pub(super) fn can_end(self) -> bool {
        matches!(self, Self::Report | Self::Change)
    }

    /// Whether finished work had its effect, as far as anyone can say yet.
    /// `is_expected`: the core saw no need to look at it.
    pub(super) fn holds(self, has_changed: Option<bool>, is_expected: bool) -> bool {
        match self {
            Self::Report | Self::Output => true,
            Self::Change => has_changed == Some(true),
            Self::Keys => is_expected && has_changed == Some(true),
            Self::Look => false,
        }
    }
}

/// Whether the work can lead to another page only by a link in the tab in front.
/// After anything else, "back" might leave a page that nobody meant.
pub(super) fn follows_links_only(work: &Work) -> bool {
    let Work::Steps(plan) = work else {
        return false;
    };
    plan.steps.iter().all(|step| {
        matches!(
            step.action,
            Action::Click { .. } | Action::Hover | Action::Scroll { .. } | Action::ScrollTo { .. }
        )
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::overlay::computer_control::steps;

    fn work(steps: Value) -> Work {
        Work::Steps(steps::parse(&json!({ "steps": steps })).unwrap())
    }

    #[test]
    fn a_step_counts_only_with_the_proof_of_its_kind() {
        let scroll = work(json!([{ "action": "scroll", "direction": "up" }]));
        assert!(Proof::of(&scroll).holds(Some(true), false));
        assert!(!Proof::of(&scroll).holds(Some(false), true));
        assert!(!Proof::of(&scroll).holds(None, true));
        let tab = work(json!([{ "action": "select_tab", "text": "A" }]));
        assert!(Proof::of(&tab).holds(None, false));
        let click = json!({ "action": "click", "target": "A" });
        assert!(!Proof::of(&work(json!([click]))).holds(Some(true), true));
        let both = work(json!([{ "action": "scroll", "direction": "up" }, click]));
        assert!(!Proof::of(&both).holds(Some(true), true));
        let keys = Proof::of(&work(json!([{ "action": "press", "text": "f5" }])));
        assert!(keys.holds(Some(true), true) && !keys.can_end());
        assert!(!keys.holds(Some(true), false) && !keys.holds(Some(false), true));
    }

    #[test]
    fn another_tab_is_never_taken_for_a_wrong_link() {
        let click = json!({ "action": "click", "target": "A" });
        let tab = json!({ "action": "select_tab", "text": "A" });
        assert!(follows_links_only(&work(json!([click]))));
        assert!(!follows_links_only(&work(json!([tab]))));
        assert!(!follows_links_only(&work(json!([click, tab]))));
    }
}
