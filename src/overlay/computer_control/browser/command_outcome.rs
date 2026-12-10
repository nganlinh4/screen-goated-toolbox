//! Typed extension outcomes for a browser command that ended without its normal
//! reply: a page JavaScript dialog blocks the tab, or a started command was not
//! answered within its bound. Each keeps the extension's effect certainty, so
//! a refusal before dispatch stays a proven no-op and an unanswered dispatch
//! stays unknown. Neither is ever a success.

use std::fmt;

use serde_json::{Value, json};

const DIALOG_OPEN: &str = "ERR_BROWSER_JAVASCRIPT_DIALOG_OPEN";
const EFFECT_UNSETTLED: &str = "ERR_BROWSER_EFFECT_UNSETTLED";
const MAX_DIALOG_KIND_CHARS: usize = 32;
const MAX_DIALOG_MESSAGE_CHARS: usize = 1024;

#[derive(Debug)]
pub(super) struct JavaScriptDialogOpen {
    kind: String,
    message: String,
    effect_may_have_occurred: bool,
}

impl fmt::Display for JavaScriptDialogOpen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a page JavaScript {} dialog is open in this tab ({:?}); its page commands are paused until the dialog is answered",
            self.kind, self.message
        )
    }
}

impl std::error::Error for JavaScriptDialogOpen {}

#[derive(Debug)]
pub(super) struct EffectUnsettled;

impl fmt::Display for EffectUnsettled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "the browser did not answer the started command within its time limit; its effect is unknown",
        )
    }
}

impl std::error::Error for EffectUnsettled {}

fn bounded_text(value: Option<&Value>, limit: usize) -> String {
    value
        .and_then(Value::as_str)
        .map(|text| text.chars().take(limit).collect())
        .unwrap_or_default()
}

/// Decode an extension failure reply that carries one of these outcomes.
pub(super) fn from_response(response: &Value) -> Option<anyhow::Error> {
    match response.get("code").and_then(Value::as_str)? {
        DIALOG_OPEN => {
            let kind = bounded_text(response.pointer("/dialog/type"), MAX_DIALOG_KIND_CHARS);
            Some(
                JavaScriptDialogOpen {
                    kind: if kind.is_empty() {
                        "unknown".to_string()
                    } else {
                        kind
                    },
                    message: bounded_text(
                        response.pointer("/dialog/message"),
                        MAX_DIALOG_MESSAGE_CHARS,
                    ),
                    // Only the extension's explicit pre-dispatch refusal proves
                    // that the command never reached the page.
                    effect_may_have_occurred: response
                        .get("effectMayHaveOccurred")
                        .and_then(Value::as_bool)
                        != Some(false),
                }
                .into(),
            )
        }
        EFFECT_UNSETTLED => Some(EffectUnsettled.into()),
        _ => None,
    }
}

/// Whether the command may have reached the page, when the error is one of
/// these outcomes.
pub(super) fn dispatch_effect(error: &anyhow::Error) -> Option<bool> {
    if let Some(dialog) = error.downcast_ref::<JavaScriptDialogOpen>() {
        return Some(dialog.effect_may_have_occurred);
    }
    error.downcast_ref::<EffectUnsettled>().map(|_| true)
}

/// The tool result for one of these outcomes.
pub(super) fn response(error: &anyhow::Error) -> Option<Value> {
    if let Some(dialog) = error.downcast_ref::<JavaScriptDialogOpen>() {
        let mut result = json!({
            "ok": false, "code": DIALOG_OPEN, "error": dialog.to_string(),
            "effect_may_have_occurred": dialog.effect_may_have_occurred,
            "javascript_dialog": {"type": dialog.kind, "message": dialog.message},
            "instruction": "A JavaScript dialog from the page is open in this browser tab and blocks its page commands. Read its message here, decide what the user wants, and answer it with browser_dialog (accept true or false, prompt_text for a prompt), then observe again. Browser page tools for this tab resume once it closes.",
        });
        if !dialog.effect_may_have_occurred {
            result["executed"] = json!(false);
        }
        return Some(result);
    }
    error.downcast_ref::<EffectUnsettled>().map(|unsettled| {
        json!({
            "ok": false, "code": EFFECT_UNSETTLED, "error": unsettled.to_string(),
            "effect_may_have_occurred": true, "effect_verified": false,
            "instruction": "The command was sent but the browser did not answer in time, so its effect is unknown. Observe the current state before relying on it or repeating the action.",
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_refused_before_dispatch_is_a_proven_no_op() {
        let error = from_response(&json!({
            "id": 1, "ok": false, "code": DIALOG_OPEN, "effectMayHaveOccurred": false,
            "dialog": {"type": "confirm", "message": "Leave?"},
        }))
        .unwrap();
        assert_eq!(dispatch_effect(&error), Some(false));
        let result = response(&error).unwrap();
        assert_eq!(result["ok"], false);
        assert_eq!(result["executed"], false);
        assert_eq!(result["effect_may_have_occurred"], false);
        assert_eq!(result["javascript_dialog"]["type"], "confirm");
        assert_eq!(result["javascript_dialog"]["message"], "Leave?");
    }

    #[test]
    fn a_dialog_that_interrupted_a_dispatch_leaves_the_effect_unknown() {
        for reply in [
            json!({"ok": false, "code": DIALOG_OPEN, "effectMayHaveOccurred": true, "dialog": {"type": "alert"}}),
            // A reply without certainty must not be read as proof of no effect.
            json!({"ok": false, "code": DIALOG_OPEN}),
        ] {
            let error = from_response(&reply).unwrap();
            assert_eq!(dispatch_effect(&error), Some(true));
            let result = response(&error).unwrap();
            assert_eq!(result["effect_may_have_occurred"], true);
            assert!(result.get("executed").is_none());
            assert!(
                result["instruction"]
                    .as_str()
                    .unwrap()
                    .contains("browser_dialog")
            );
        }
    }

    #[test]
    fn an_unanswered_command_is_never_success() {
        let error = from_response(&json!({"ok": false, "code": EFFECT_UNSETTLED})).unwrap();
        assert_eq!(dispatch_effect(&error), Some(true));
        let result = response(&error).unwrap();
        assert_eq!(result["ok"], false);
        assert_eq!(result["effect_may_have_occurred"], true);
        assert_eq!(result["effect_verified"], false);
    }

    #[test]
    fn page_controlled_dialog_text_is_bounded() {
        let error = from_response(&json!({
            "ok": false, "code": DIALOG_OPEN, "effectMayHaveOccurred": false,
            "dialog": {"type": "t".repeat(100), "message": "m".repeat(5000)},
        }))
        .unwrap();
        let result = response(&error).unwrap();
        let dialog = &result["javascript_dialog"];
        assert_eq!(
            dialog["type"].as_str().unwrap().chars().count(),
            MAX_DIALOG_KIND_CHARS
        );
        assert_eq!(
            dialog["message"].as_str().unwrap().chars().count(),
            MAX_DIALOG_MESSAGE_CHARS
        );
    }

    #[test]
    fn other_failures_are_not_reinterpreted() {
        assert!(from_response(&json!({"ok": false, "code": "ERR_OTHER"})).is_none());
        assert!(from_response(&json!({"ok": false})).is_none());
        assert!(dispatch_effect(&anyhow::anyhow!("plain")).is_none());
    }
}
