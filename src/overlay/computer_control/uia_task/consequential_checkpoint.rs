//! Host-side ledger that decides consequential-effect checkpoints.
//!
//! A refusal records a block keyed by the control's stable identity, the verb
//! and the structural risk. A later confirmation claim on that key is admitted
//! when a user turn was committed after the block (the user actually had the
//! chance to answer), or when the independent request-contract quorum over the
//! user's own turns covers that exact effect. Code compares only identities
//! and turn order; the model interprets what the user said.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};

use super::super::controller::checkpoint::{CheckpointAuthority, ConsequentialEffect, RiskTarget};
use super::request_authorization::AuthorizationDecision;
use super::resource_authorization::ResourceAuthorization;

const MAX_BLOCKS: usize = 32;
const CONFIRMATION_REQUIRED: &str = "ERR_CONSEQUENTIAL_CONFIRMATION_REQUIRED";
const USER_REPLY_REQUIRED: &str = "ERR_CONSEQUENTIAL_USER_REPLY_REQUIRED";
const TAB_PENDING: &str = "ERR_CONSEQUENTIAL_CHECKPOINT_PENDING";

struct Block {
    target: RiskTarget,
    verb: &'static str,
    risk: String,
    /// The first refusal; a user turn after it can answer the question.
    first_turn: u64,
    /// The latest refusal; it holds script and raw keys on its tab until the
    /// next user turn.
    last_turn: u64,
}

impl Block {
    fn matches(&self, effect: &ConsequentialEffect) -> bool {
        self.target == effect.target && self.verb == effect.verb && self.risk == effect.risk
    }
}

#[derive(Default)]
pub(super) struct ConsequentialLedger {
    blocks: VecDeque<Block>,
}

impl ConsequentialLedger {
    /// Blocks belong to the active goal lineage and to the user's immediate
    /// reply: a turn that answers the question may begin as a new goal when
    /// the model asked and ended its turn. Any later unrelated goal finds none.
    pub(super) fn begin_turn(&mut self, turn_id: u64, inherit: bool) {
        if !inherit {
            self.blocks
                .retain(|block| block.last_turn.saturating_add(1) >= turn_id);
        }
    }

    pub(super) fn admit(
        &mut self,
        effect: &ConsequentialEffect,
        turn_id: u64,
        request_contract: impl FnOnce(&Value) -> AuthorizationDecision,
    ) -> Result<Value, Value> {
        if !effect.confirm {
            return Err(self.refuse(effect, turn_id));
        }
        let index = self.blocks.iter().position(|block| block.matches(effect));
        if let Some(index) = index
            && self.blocks[index].first_turn < turn_id
        {
            let first_turn = self.blocks[index].first_turn;
            self.blocks.remove(index);
            return Ok(json!({
                "basis": "user_turn_after_block",
                "blocked_turn_id": first_turn,
                "confirming_turn_id": turn_id,
                "verb": effect.verb,
                "risk": effect.risk,
            }));
        }
        let decision = request_contract(&effect.proposal());
        if decision.authorized {
            if let Some(index) = index {
                self.blocks.remove(index);
            }
            return Ok(json!({
                "basis": "request_contract",
                "verb": effect.verb,
                "risk": effect.risk,
                "request_contract": decision.result,
            }));
        }
        let mut refusal = self.refuse(effect, turn_id);
        refusal["code"] = json!(USER_REPLY_REQUIRED);
        refusal["instruction"] = json!(
            "Your confirm:true is a claim the host could not verify: no user turn has answered since this control was refused, and the user's own requests do not establish this exact effect. Ask the user now, name what it commits, and wait for their reply; no further tools run this turn. Retry with confirm:true only after they agree."
        );
        // A refused self-confirmation closes the turn: the model speaks its
        // question and the user's reply continues this goal.
        refusal["terminal_blocker"] = json!(true);
        refusal["consequential_checkpoint"]["request_contract"] = decision.result;
        Err(refusal)
    }

    /// Record the block and return its proven-no-effect refusal.
    pub(super) fn refuse(&mut self, effect: &ConsequentialEffect, turn_id: u64) -> Value {
        let first_turn = match self.blocks.iter_mut().find(|block| block.matches(effect)) {
            Some(block) => {
                block.last_turn = turn_id;
                block.first_turn
            }
            None => {
                if self.blocks.len() >= MAX_BLOCKS {
                    self.blocks.pop_front();
                }
                self.blocks.push_back(Block {
                    target: effect.target.clone(),
                    verb: effect.verb,
                    risk: effect.risk.clone(),
                    first_turn: turn_id,
                    last_turn: turn_id,
                });
                turn_id
            }
        };
        let retry = if effect.route == "act" || effect.route == "do_steps" {
            "If they agree, retry the same action on this control with confirm:true."
        } else {
            "Pointer tools cannot confirm. If they agree, observe and use act (verb click) on this control with confirm:true."
        };
        json!({
            "ok": false,
            "code": CONFIRMATION_REQUIRED,
            "blocked": format!(
                "Did NOT {} {}: a consequential action that needs the user's confirmation.",
                effect.verb,
                effect.describe()
            ),
            "instruction": format!(
                "Ask the user whether they want exactly this (say what it commits), then stop and wait for their reply. Do not perform it through another tool or route. {retry}"
            ),
            "consequential_checkpoint": {
                "status": "blocked",
                "route": effect.route,
                "verb": effect.verb,
                "risk": effect.risk,
                "blocked_turn_id": first_turn,
                "target_tab_id": effect.target.tab_id(),
            },
            "effect_may_have_occurred": false,
            "effect_verified": false,
            "executed": false,
        })
    }

    /// Arbitrary page script and raw keys cannot be bound to a control. They
    /// are refused on a tab whose block was refused in this same user turn;
    /// an unresolved tab (`None`) is held by a block on any tab.
    pub(super) fn pending_on_tab(&self, tab_id: Option<i64>, turn_id: u64) -> Option<Value> {
        let block = self.blocks.iter().find(|block| {
            block.last_turn == turn_id
                && block
                    .target
                    .tab_id()
                    .is_some_and(|blocked| tab_id.is_none_or(|tab| tab == blocked))
        })?;
        let tab_id = block.target.tab_id();
        Some(json!({
            "ok": false,
            "code": TAB_PENDING,
            "error": format!(
                "this tab has a consequential control ({}) waiting for the user's reply",
                block.risk
            ),
            "instruction": "Ask the user and wait for their reply. Page script and raw keyboard input to this tab stay unavailable until the user answers.",
            "target_tab_id": tab_id,
            "effect_may_have_occurred": false,
            "effect_verified": false,
            "executed": false,
        }))
    }
}

/// The ledger and request-contract quorum bound to one dispatched action.
pub(super) struct TurnCheckpoint<'a> {
    ledger: RefCell<&'a mut ConsequentialLedger>,
    requests: RefCell<&'a mut ResourceAuthorization>,
    turn_id: u64,
    cancel: &'a AtomicBool,
    action: Option<super::super::telemetry::ActionTrace>,
}

impl<'a> TurnCheckpoint<'a> {
    pub(super) fn new(
        ledger: &'a mut ConsequentialLedger,
        requests: &'a mut ResourceAuthorization,
        turn_id: u64,
        cancel: &'a AtomicBool,
        action: Option<super::super::telemetry::ActionTrace>,
    ) -> Self {
        Self {
            ledger: RefCell::new(ledger),
            requests: RefCell::new(requests),
            turn_id,
            cancel,
            action,
        }
    }
}

impl CheckpointAuthority for TurnCheckpoint<'_> {
    fn admit(&self, effect: &ConsequentialEffect) -> Result<Value, Value> {
        let decision = self
            .ledger
            .borrow_mut()
            .admit(effect, self.turn_id, |proposal| {
                self.requests.borrow_mut().evaluate_consequential_effect(
                    proposal,
                    self.cancel,
                    self.action,
                )
            });
        super::super::telemetry::event(
            "consequential_checkpoint",
            "computer_control",
            super::super::telemetry::Privacy::Safe,
            json!({
                "route": effect.route,
                "verb": effect.verb,
                "confirm_claimed": effect.confirm,
                "admitted": decision.is_ok(),
                "basis": decision.as_ref().ok().and_then(|receipt| receipt.get("basis")).cloned(),
                "code": decision.as_ref().err().and_then(|refusal| refusal.get("code")).cloned(),
            }),
        );
        decision
    }
}

#[cfg(test)]
#[path = "consequential_checkpoint_tests.rs"]
mod tests;
