use super::*;
use crate::overlay::computer_control::controller::checkpoint::test_pointer_effect;

fn effect(confirm: bool) -> ConsequentialEffect {
    effect_on("node-a", "submit", confirm)
}

fn effect_on(element_id: &str, verb: &'static str, confirm: bool) -> ConsequentialEffect {
    let mut effect = test_pointer_effect(7, element_id, "act");
    effect.verb = verb;
    effect.confirm = confirm;
    effect
}

fn quorum(authorized: bool) -> impl FnOnce(&Value) -> AuthorizationDecision {
    move |_| AuthorizationDecision {
        authorized,
        result: json!({"authorized": authorized}),
    }
}

fn unreachable_quorum(_: &Value) -> AuthorizationDecision {
    panic!("the request-contract quorum must not decide this attempt")
}

#[test]
fn a_first_attempt_confirmation_claim_is_refused_without_independent_support() {
    let mut ledger = ConsequentialLedger::default();
    let refusal = ledger.admit(&effect(true), 5, quorum(false)).unwrap_err();
    assert_eq!(refusal["code"], USER_REPLY_REQUIRED);
    assert_eq!(refusal["executed"], false);
    assert_eq!(refusal["effect_may_have_occurred"], false);
    assert!(
        refusal["instruction"]
            .as_str()
            .unwrap()
            .contains("wait for their reply")
    );
    // The refusal itself is the block a later user reply can answer.
    assert_eq!(ledger.blocks.len(), 1);
}

#[test]
fn a_confirmation_after_a_block_without_a_user_turn_is_refused() {
    let mut ledger = ConsequentialLedger::default();
    let first = ledger
        .admit(&effect(false), 5, unreachable_quorum)
        .unwrap_err();
    assert_eq!(first["code"], CONFIRMATION_REQUIRED);
    assert!(
        first["instruction"]
            .as_str()
            .unwrap()
            .contains("wait for their reply")
    );
    let retry = ledger.admit(&effect(true), 5, quorum(false)).unwrap_err();
    assert_eq!(retry["code"], USER_REPLY_REQUIRED);
    assert_eq!(retry["consequential_checkpoint"]["blocked_turn_id"], 5);
}

#[test]
fn a_confirmation_after_a_block_and_a_user_turn_is_admitted_once() {
    let mut ledger = ConsequentialLedger::default();
    ledger
        .admit(&effect(false), 5, unreachable_quorum)
        .unwrap_err();
    let admitted = ledger.admit(&effect(true), 6, unreachable_quorum).unwrap();
    assert_eq!(admitted["basis"], "user_turn_after_block");
    assert_eq!(admitted["blocked_turn_id"], 5);
    assert_eq!(admitted["confirming_turn_id"], 6);
    // The admission consumed the block; another attempt needs a new answer.
    assert!(ledger.admit(&effect(true), 6, quorum(false)).is_err());
}

#[test]
fn a_user_turn_answers_only_the_exact_blocked_key() {
    let mut ledger = ConsequentialLedger::default();
    ledger
        .admit(&effect(false), 5, unreachable_quorum)
        .unwrap_err();
    for other in [
        effect_on("node-b", "submit", true),
        effect_on("node-a", "click", true),
    ] {
        assert!(ledger.admit(&other, 6, quorum(false)).is_err());
    }
    let mut different_risk = effect(true);
    different_risk.risk = "clears the form".into();
    assert!(ledger.admit(&different_risk, 6, quorum(false)).is_err());
}

#[test]
fn the_independent_request_contract_is_the_second_admissible_basis() {
    let mut ledger = ConsequentialLedger::default();
    let admitted = ledger.admit(&effect(true), 5, quorum(true)).unwrap();
    assert_eq!(admitted["basis"], "request_contract");
    ledger
        .admit(&effect(false), 5, unreachable_quorum)
        .unwrap_err();
    ledger.admit(&effect(true), 5, quorum(true)).unwrap();
    assert!(ledger.blocks.is_empty());
}

#[test]
fn the_reply_turn_and_a_continuation_keep_blocks_but_a_later_goal_does_not() {
    let mut ledger = ConsequentialLedger::default();
    // The model asked and ended its turn; the user's reply is a new goal.
    ledger
        .admit(&effect(false), 5, unreachable_quorum)
        .unwrap_err();
    ledger.begin_turn(6, false);
    assert!(ledger.admit(&effect(true), 6, unreachable_quorum).is_ok());

    // A continuation keeps the question open across intervening turns.
    ledger
        .admit(&effect(false), 7, unreachable_quorum)
        .unwrap_err();
    ledger.begin_turn(9, true);
    assert!(ledger.admit(&effect(true), 9, unreachable_quorum).is_ok());

    // An unrelated goal after another user turn cannot answer it.
    ledger
        .admit(&effect(false), 10, unreachable_quorum)
        .unwrap_err();
    ledger.begin_turn(12, false);
    assert!(ledger.blocks.is_empty());
    assert!(ledger.admit(&effect(true), 12, quorum(false)).is_err());
}

#[test]
fn an_unverified_self_confirmation_closes_the_turn_but_a_missing_one_does_not() {
    let mut ledger = ConsequentialLedger::default();
    let unconfirmed = ledger
        .admit(&effect(false), 5, unreachable_quorum)
        .unwrap_err();
    assert!(unconfirmed.get("terminal_blocker").is_none());
    let claimed = ledger.admit(&effect(true), 5, quorum(false)).unwrap_err();
    assert_eq!(claimed["terminal_blocker"], true);
    assert_eq!(
        claimed["consequential_checkpoint"]["request_contract"]["authorized"],
        false
    );
}

#[test]
fn pointer_routes_record_the_block_and_point_to_a_confirmable_action() {
    let mut ledger = ConsequentialLedger::default();
    let mut pointer = effect_on("node-a", "click", false);
    pointer.route = "click_target";
    let refusal = ledger.refuse(&pointer, 5);
    assert_eq!(refusal["code"], CONFIRMATION_REQUIRED);
    assert!(
        refusal["instruction"]
            .as_str()
            .unwrap()
            .contains("act (verb click)")
    );
    let confirmed = effect_on("node-a", "click", true);
    assert!(ledger.admit(&confirmed, 6, unreachable_quorum).is_ok());
}

#[test]
fn script_and_raw_keys_wait_only_for_the_current_turn_block_on_its_tab() {
    let mut ledger = ConsequentialLedger::default();
    ledger
        .admit(&effect(false), 5, unreachable_quorum)
        .unwrap_err();
    let pending = ledger
        .pending_on_tab(Some(7), 5)
        .expect("same-turn block holds the tab");
    assert_eq!(pending["code"], TAB_PENDING);
    assert_eq!(pending["target_tab_id"], 7);
    assert_eq!(pending["executed"], false);
    assert!(ledger.pending_on_tab(Some(8), 5).is_none());
    // An unresolved tab is held by a block on any tab.
    assert!(ledger.pending_on_tab(None, 5).is_some());
    // The user's next turn lifts the hold; the control itself stays gated.
    assert!(ledger.pending_on_tab(Some(7), 6).is_none());
    assert!(ledger.admit(&effect(true), 6, unreachable_quorum).is_ok());
    // A repeated refusal in a new turn holds the tab again.
    ledger
        .admit(&effect(false), 7, unreachable_quorum)
        .unwrap_err();
    assert!(ledger.pending_on_tab(Some(7), 7).is_some());
}

#[test]
fn the_ledger_is_bounded() {
    let mut ledger = ConsequentialLedger::default();
    for index in 0..(MAX_BLOCKS + 5) {
        ledger.refuse(&effect_on(&format!("node-{index}"), "click", false), 1);
    }
    assert_eq!(ledger.blocks.len(), MAX_BLOCKS);
}
