//! Every failed attempt of one chain step, so the step reports the cause
//! that matters instead of whatever the last fallback happened to meet.

use crate::config::Config;
use crate::user_failure::{FailureKind, UserFailure};

/// A request that produced no value: the cause worded for the user, and the
/// error itself for its log line and for outcomes with their own words.
#[derive(Debug)]
pub(crate) struct StepFailure {
    pub failure: UserFailure,
    pub error: anyhow::Error,
}

impl StepFailure {
    pub fn new(error: anyhow::Error, provider: &str, model: &str) -> Self {
        Self {
            failure: UserFailure::from_error(&error).at(provider, Some(model)),
            error,
        }
    }
}

pub(crate) struct AttemptLog {
    chosen_model_id: String,
    attempts: Vec<(String, UserFailure)>,
}

impl AttemptLog {
    pub fn new(chosen_model_id: &str) -> Self {
        Self {
            chosen_model_id: chosen_model_id.to_string(),
            attempts: Vec::new(),
        }
    }

    pub fn record(&mut self, model_id: &str, failure: UserFailure) {
        self.attempts.push((model_id.to_string(), failure));
    }

    /// The cause to report once no model is left to try: the chosen model's
    /// own cause when it tells the user something, otherwise the most
    /// actionable cause any attempt met (a key or quota over a timeout).
    pub fn reported(&self) -> Option<&UserFailure> {
        let chosen = self
            .attempts
            .iter()
            .find(|(model_id, _)| *model_id == self.chosen_model_id)
            .map(|(_, failure)| failure)
            .filter(|failure| failure.kind != FailureKind::Other);
        chosen.or_else(|| most_actionable(self.attempts.iter().map(|(_, failure)| failure)))
    }
}

/// The cause that tells the user most among several; on a tie the earliest
/// attempt, the one closest to the chosen model, wins.
pub(crate) fn most_actionable<'a>(
    failures: impl DoubleEndedIterator<Item = &'a UserFailure>,
) -> Option<&'a UserFailure> {
    failures
        .rev()
        .max_by_key(|failure| failure.kind.actionability())
}

/// The model's name as the model list shows it, falling back to its API name.
pub(crate) fn model_label(model_id: &str, api_name: &str, config: &Config) -> String {
    crate::model_config::get_model_by_id_with_custom(model_id, &config.custom_models)
        .map(|model| model.localized_name(&config.ui_language).to_string())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| api_name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(raw: &str, provider: &str, model: &str) -> UserFailure {
        UserFailure::from_text(raw).at(provider, Some(model))
    }

    #[test]
    fn the_chosen_models_own_cause_wins_over_the_last_fallback() {
        let mut log = AttemptLog::new("chosen");
        log.record(
            "chosen",
            failure("INVALID_API_KEY:gemini", "google", "Flash"),
        );
        log.record(
            "fallback",
            failure("Groq API HTTP 503: over capacity", "groq", "Llama"),
        );
        let reported = log.reported().unwrap();
        assert_eq!(reported.kind, FailureKind::InvalidKey);
        assert_eq!(reported.text("en", None).0, "Invalid Gemini API key!");
    }

    #[test]
    fn an_unclassified_chosen_cause_yields_to_an_actionable_one() {
        let mut log = AttemptLog::new("chosen");
        log.record("chosen", failure("socket closed oddly", "google", "Flash"));
        log.record("first", failure("NO_API_KEY:openrouter", "openrouter", "A"));
        log.record("second", failure("request timed out", "groq", "B"));
        assert_eq!(log.reported().unwrap().kind, FailureKind::MissingKey);

        let mut log = AttemptLog::new("chosen");
        log.record("other", failure("request timed out", "groq", "B"));
        log.record("last", failure("Gemini API HTTP 503", "google", "C"));
        assert_eq!(log.reported().unwrap().model.as_deref(), Some("B"));
    }
}
