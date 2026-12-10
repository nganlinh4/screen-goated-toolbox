//! Answers the page JavaScript dialog (alert, confirm, prompt, beforeunload)
//! that blocks a controlled tab. The extension admits only this command while
//! a dialog is open, so the dialog can be answered without screen input.

use serde_json::{Value, json};

use super::bridge;

const METHOD: &str = "Page.handleJavaScriptDialog";
const MAX_PROMPT_TEXT_CHARS: usize = 4096;

/// A validated dialog answer.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) struct DialogAnswer {
    pub accept: bool,
    /// Sent only when accepting a prompt dialog.
    pub prompt_text: Option<String>,
}

impl DialogAnswer {
    /// Validate model arguments before anything reaches the browser.
    pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Self, Value> {
        let accept = args
            .get("accept")
            .and_then(Value::as_bool)
            .ok_or_else(|| argument_error("accept must be true or false"))?;
        let prompt_text = match args.get("prompt_text") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if text.chars().count() <= MAX_PROMPT_TEXT_CHARS => {
                Some(text.clone())
            }
            Some(Value::String(_)) => {
                return Err(argument_error(&format!(
                    "prompt_text exceeds {MAX_PROMPT_TEXT_CHARS} characters"
                )));
            }
            Some(_) => return Err(argument_error("prompt_text must be a string")),
        };
        Ok(Self {
            accept,
            prompt_text: prompt_text.filter(|_| accept),
        })
    }

    fn params(&self) -> Value {
        let mut params = json!({"accept": self.accept});
        if let Some(text) = &self.prompt_text {
            params["promptText"] = json!(text);
        }
        params
    }

    fn action(&self) -> &'static str {
        if self.accept { "accepted" } else { "dismissed" }
    }
}

/// Answer the dialog on `tab_id` (the extension's current tab when `None`).
pub(in crate::overlay::computer_control) fn answer_javascript_dialog(
    answer: &DialogAnswer,
    tab_id: Option<i64>,
) -> Value {
    if let Some(result) = super::conn_guard() {
        return tag_target(result, tab_id);
    }
    let response = match tab_id {
        Some(tab_id) => bridge::cdp_on_tab(METHOD, answer.params(), tab_id),
        None => bridge::cdp(METHOD, answer.params()),
    };
    let result = match response {
        Ok(_) => success(answer),
        Err(error) => failure(error),
    };
    tag_target(result, tab_id)
}

fn success(answer: &DialogAnswer) -> Value {
    json!({
        "ok": true,
        "dialog_action": answer.action(),
        "prompt_text_sent": answer.prompt_text.is_some(),
        "effect_may_have_occurred": true,
        "structured_receipt": {
            "operation_complete": true,
            "desktop_grounding": "not_applicable",
        },
        "instruction": "The dialog was answered. Observe the page again before the next action.",
    })
}

/// A refusal before dispatch is a proven no-op; every other failure keeps the
/// transport's own effect certainty.
fn failure(error: anyhow::Error) -> Value {
    let effect = super::bridge_wait::dispatch_effect(&error);
    let mut result = super::err(error);
    if let Some(object) = result.as_object_mut()
        && !object.contains_key("effect_may_have_occurred")
    {
        let effect = effect.unwrap_or(true);
        object.insert("effect_may_have_occurred".to_string(), json!(effect));
        if !effect {
            object.insert("executed".to_string(), json!(false));
        }
    }
    result
}

fn argument_error(error: &str) -> Value {
    json!({
        "ok": false,
        "code": "ERR_BROWSER_DIALOG_ARGUMENT",
        "error": error,
        "effect_may_have_occurred": false,
        "effect_verified": false,
        "executed": false,
    })
}

fn tag_target(mut result: Value, tab_id: Option<i64>) -> Value {
    if let (Some(tab_id), Some(object)) = (tab_id, result.as_object_mut()) {
        object.insert("target_tab_id".to_string(), json!(tab_id));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_text_is_sent_only_when_accepting() {
        let accept = DialogAnswer::parse(&json!({"accept": true, "prompt_text": "42"})).unwrap();
        assert_eq!(accept.params(), json!({"accept": true, "promptText": "42"}));
        assert_eq!(success(&accept)["dialog_action"], "accepted");
        assert_eq!(success(&accept)["prompt_text_sent"], true);
        let dismiss =
            DialogAnswer::parse(&json!({"accept": false, "prompt_text": "ignored"})).unwrap();
        assert_eq!(dismiss.params(), json!({"accept": false}));
        assert_eq!(success(&dismiss)["dialog_action"], "dismissed");
        assert_eq!(success(&dismiss)["prompt_text_sent"], false);
    }

    #[test]
    fn invalid_arguments_are_refused_before_dispatch() {
        for args in [
            json!({}),
            json!({"accept": "yes"}),
            json!({"accept": true, "prompt_text": 5}),
            json!({"accept": true, "prompt_text": "x".repeat(MAX_PROMPT_TEXT_CHARS + 1)}),
        ] {
            let error = DialogAnswer::parse(&args).unwrap_err();
            assert_eq!(error["code"], "ERR_BROWSER_DIALOG_ARGUMENT");
            assert_eq!(error["executed"], false);
            assert_eq!(error["effect_may_have_occurred"], false);
        }
    }

    #[test]
    fn failures_keep_the_transport_effect_certainty() {
        let before = failure(super::super::bridge_wait::unavailable_before_dispatch());
        assert_eq!(before["effect_may_have_occurred"], false);
        assert_eq!(before["executed"], false);
        let lost = failure(anyhow::anyhow!("response lost"));
        assert_eq!(lost["effect_may_have_occurred"], true);
        assert!(lost.get("executed").is_none());
        let settling = failure(anyhow::Error::new(
            super::super::effect_barrier::EffectSettling,
        ));
        assert_eq!(settling["code"], "ERR_BROWSER_EFFECT_SETTLING");
        assert_eq!(settling["effect_may_have_occurred"], false);
    }
}
