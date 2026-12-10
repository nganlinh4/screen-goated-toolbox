//! `browser_dialog`: answer the page JavaScript dialog blocking the routed tab.

use super::*;

pub(super) fn dispatch(brain: &Brain, args: &Value, route: TabRoute) -> Value {
    let answer = match super::super::super::browser::DialogAnswer::parse(args) {
        Ok(answer) => answer,
        Err(refusal) => return refusal,
    };
    let tab_id = match route {
        TabRoute::Exact(tab_id) => Some(tab_id),
        TabRoute::Current => None,
    };
    // Dismissing never commits anything. Accepting waits, like page script,
    // while a consequential control on this tab awaits the user's reply.
    if answer.accept {
        let held_tab = tab_id.or_else(|| super::super::super::browser::active_tab_id().ok());
        if let Err(refusal) = brain.tab_checkpoint(held_tab) {
            return refusal;
        }
    }
    super::super::super::browser::answer_javascript_dialog(&answer, tab_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::controller::checkpoint::test_pointer_effect;

    #[test]
    fn accepting_waits_for_a_pending_checkpoint_and_bad_arguments_fail_first() {
        let mut brain = Brain::new(None);
        brain.begin_job(5, None, false);
        brain
            .consequential
            .refuse(&test_pointer_effect(7, "node-a", "click_target"), 5);
        let held = dispatch(&brain, &json!({"accept": true}), TabRoute::Exact(7));
        assert_eq!(held["code"], "ERR_CONSEQUENTIAL_CHECKPOINT_PENDING");
        assert_eq!(held["effect_may_have_occurred"], false);
        let invalid = dispatch(&brain, &json!({"accept": "yes"}), TabRoute::Exact(7));
        assert_eq!(invalid["code"], "ERR_BROWSER_DIALOG_ARGUMENT");
    }
}
