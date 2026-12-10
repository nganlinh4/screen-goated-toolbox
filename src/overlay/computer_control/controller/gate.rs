//! Safety gates — invariants enforced in CODE, not asked of the model in prose.
//!
//! Each returns a *reasoned refusal* the model must read and work around (ask
//! the user, fill the field, or restate intent), never a silent swallow.
//! Moving these out of the prompt is the de-pollution: the rules become
//! deterministic and the system instruction shrinks.
//!
//! Consequential-action checkpoints use only structural metadata exposed by the
//! controlled surface, and the host authority — never the model's own
//! `confirm` flag — decides them. Code never infers permission from phrases.

use serde_json::{Value, json};

use super::Verb;
use super::checkpoint::{CheckpointAuthority, ConsequentialEffect};
use super::world::{IndexedElement, WorldState};

pub enum Gate {
    /// Proceed; carries the checkpoint admission receipt when one was needed.
    Allow(Option<Value>),
    /// A complete refusal before any input; it always carries `blocked`.
    Block(Value),
}

/// Decide whether to allow `verb` on `el`. `confirm` is the acting model's
/// claim; only `authority` can turn it into an admission.
pub fn gate_action(
    ws: &WorldState,
    el: &IndexedElement,
    verb: Verb,
    confirm: bool,
    route: &'static str,
    authority: &dyn CheckpointAuthority,
) -> Gate {
    // 1) Premature submit — required fields still empty in the SAME form. A
    //    form that cannot be submitted never reaches the checkpoint.
    if matches!(verb, Verb::Submit | Verb::Click | Verb::Activate) && el.submit {
        let empty = ws.empty_required_in_form(el);
        if !empty.is_empty() {
            return blocked(format!(
                "Did not submit - required field(s) still empty: {}. Fill them first; if you don't have a value, ASK \
the user (never invent personal data from what's on screen).",
                empty.join(", ")
            ));
        }
        let unknown = ws.unobserved_required_in_form(el);
        if !unknown.is_empty() {
            return blocked(format!(
                "Did not submit - required field values are unobserved: {}. Inspect or fill them and re-observe before submitting.",
                unknown.join(", ")
            ));
        }
    }

    // 2) Consequential / high-stakes — a CHECKPOINT decided by the host.
    match ConsequentialEffect::for_element(ws, el, verb, route, confirm) {
        Some(effect) => match authority.admit(&effect) {
            Ok(receipt) => Gate::Allow(Some(receipt)),
            Err(refusal) => Gate::Block(refusal),
        },
        None => Gate::Allow(None),
    }
}

fn blocked(reason: String) -> Gate {
    Gate::Block(json!({
        "ok": false,
        "blocked": reason,
        "effect_may_have_occurred": false,
        "executed": false,
    }))
}

/// The human-readable reason inside a refusal.
pub fn reason(refusal: &Value) -> &str {
    refusal
        .get("blocked")
        .and_then(Value::as_str)
        .unwrap_or("blocked by a structural gate")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::controller::world::{
        ElHandle, SurfaceIdentity, WorldState,
    };
    use std::cell::RefCell;

    /// Records every checkpoint it is asked to decide and answers with a
    /// fixed decision, standing in for the host ledger.
    struct Authority {
        admit: bool,
        seen: RefCell<Vec<ConsequentialEffect>>,
    }

    impl Authority {
        fn new(admit: bool) -> Self {
            Self {
                admit,
                seen: RefCell::new(Vec::new()),
            }
        }
    }

    impl CheckpointAuthority for Authority {
        fn admit(&self, effect: &ConsequentialEffect) -> Result<Value, Value> {
            self.seen.borrow_mut().push(effect.clone());
            if self.admit {
                Ok(json!({"basis": "test"}))
            } else {
                Err(json!({"ok": false, "blocked": "host refused", "code": "TEST"}))
            }
        }
    }

    fn world(elements: Vec<IndexedElement>) -> WorldState {
        WorldState {
            elements,
            url: None,
            title: None,
            identity: SurfaceIdentity::Native {
                hwnd: 1,
                pid: 2,
                generation: 1,
            },
        }
    }

    #[test]
    fn unknown_required_value_blocks_submit_without_claiming_it_is_empty() {
        let mut field = element(1, "field", None, true);
        field.value_preview = Some("partial text".into());
        let submit = element(2, "submit", None, false);
        let world = world(vec![field, submit.clone()]);
        let authority = Authority::new(true);
        let Gate::Block(refusal) =
            gate_action(&world, &submit, Verb::Submit, false, "act", &authority)
        else {
            panic!("unknown required field was accepted")
        };
        assert!(reason(&refusal).contains("unobserved"));
        assert!(!reason(&refusal).contains("still empty"));
    }

    fn element(id: u32, name: &str, value: Option<&str>, required: bool) -> IndexedElement {
        IndexedElement {
            id,
            role: if required { "textbox" } else { "button" }.to_string(),
            name: name.to_string(),
            value: value.map(str::to_string),
            value_preview: None,
            editable: required,
            protected: false,
            state: None,
            enabled: true,
            required,
            submit: !required,
            form: Some(1),
            risk: None,
            handle: ElHandle::Native {
                cx: 1,
                cy: 1,
                provider_name: name.into(),
                automation_id: "gate-id".into(),
                runtime_id: vec![i32::try_from(id).unwrap()],
            },
        }
    }

    #[test]
    fn activate_cannot_bypass_required_submit_gate() {
        let field = element(1, "field", Some(""), true);
        let submit = element(2, "submit", None, false);
        let world = world(vec![field, submit.clone()]);
        let authority = Authority::new(true);
        assert!(matches!(
            gate_action(&world, &submit, Verb::Activate, false, "act", &authority),
            Gate::Block(_)
        ));
        assert!(authority.seen.borrow().is_empty());
    }

    #[test]
    fn the_confirmation_flag_is_a_claim_decided_by_the_host_authority() {
        let mut risky = element(1, "commit", None, false);
        risky.risk = Some("commits an external effect".to_string());
        let world = world(vec![risky.clone()]);

        // The model's confirm:true no longer clears the checkpoint by itself.
        let refusing = Authority::new(false);
        let Gate::Block(refusal) = gate_action(&world, &risky, Verb::Click, true, "act", &refusing)
        else {
            panic!("a self-confirmed consequential click bypassed the host")
        };
        assert_eq!(reason(&refusal), "host refused");
        let seen = refusing.seen.borrow();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].confirm);
        assert_eq!(seen[0].verb, "click");
        assert_eq!(seen[0].risk, "commits an external effect");
        drop(seen);

        let admitting = Authority::new(true);
        let Gate::Allow(Some(receipt)) =
            gate_action(&world, &risky, Verb::Submit, false, "do_steps", &admitting)
        else {
            panic!("an admitted checkpoint did not carry its receipt")
        };
        assert_eq!(receipt["basis"], "test");
        assert_eq!(admitting.seen.borrow()[0].route, "do_steps");
    }

    #[test]
    fn fill_and_select_never_raise_the_checkpoint() {
        let mut risky = element(1, "commit", None, false);
        risky.risk = Some("clears the form".to_string());
        risky.submit = false;
        let world = world(vec![risky.clone()]);
        let authority = Authority::new(false);
        for verb in [Verb::Fill, Verb::Select] {
            assert!(matches!(
                gate_action(&world, &risky, verb, false, "act", &authority),
                Gate::Allow(None)
            ));
        }
        assert!(authority.seen.borrow().is_empty());
    }
}
