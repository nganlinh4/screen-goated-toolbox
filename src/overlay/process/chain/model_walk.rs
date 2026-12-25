//! Asks one model after another until one answers. Preset steps, refine and
//! recordings share this loop, so all of them leave a failing or silent model in
//! the same way.

use std::collections::HashSet;

use super::attempt_log::{AttemptLog, StepFailure, model_label};
use crate::config::Config;
use crate::model_config::ModelConfig;
use crate::retry_model_chain::{
    ChainFailure, RetryOrder, claim_model_attempt, preflight_skip_reason, record_chain_failure,
    record_model_success, release_model_probe, skip_failure,
};
use crate::user_failure::UserFailure;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WalkModel {
    pub id: String,
    pub full_name: String,
    pub provider: String,
}

impl WalkModel {
    pub fn label(&self, config: &Config) -> String {
        model_label(&self.id, &self.full_name, config)
    }
}

impl From<ModelConfig> for WalkModel {
    fn from(model: ModelConfig) -> Self {
        Self {
            id: model.id,
            full_name: model.full_name,
            provider: model.provider,
        }
    }
}

pub(crate) struct ModelWalk<'a> {
    pub first: WalkModel,
    /// The user's own choice, whose cause is reported first when every model fails.
    pub chosen_id: &'a str,
    /// Where to go after a failure; without it only `first` is asked.
    pub order: Option<&'a dyn RetryOrder>,
    pub search_enabled: bool,
    pub config: &'a Config,
}

/// The walk leaves `from` because of `failure` and asks `to` next.
pub(crate) struct Fallback<'a> {
    pub from: &'a WalkModel,
    pub to: &'a WalkModel,
    pub failure: &'a UserFailure,
    pub error: &'a anyhow::Error,
}

impl ModelWalk<'_> {
    /// Returns the last model asked together with its answer, or with the cause
    /// that matters most among all attempts. `is_final` ends the walk on errors
    /// no other model can repair, such as a cancellation or a recording without
    /// speech. An empty answer counts as a failure.
    pub fn run(
        self,
        is_final: impl Fn(&anyhow::Error) -> bool,
        mut on_fallback: impl FnMut(Fallback<'_>),
        mut attempt: impl FnMut(&WalkModel) -> anyhow::Result<String>,
    ) -> (WalkModel, Result<String, StepFailure>) {
        let Self {
            first: mut current,
            chosen_id,
            order,
            search_enabled,
            config,
        } = self;
        let _retry_owner = crate::api::client::retry_policy::ChainRetryGuard::new(order.is_some());
        let mut failed_ids: Vec<String> = Vec::new();
        let mut blocked_providers: HashSet<String> = HashSet::new();
        let mut attempts = AttemptLog::new(chosen_id);
        loop {
            let skip_reason = order.and_then(|_| {
                preflight_skip_reason(&current.id, &current.provider, config, &blocked_providers)
                    .or_else(|| claim_model_attempt(&current.id))
            });
            // A skipped model sent nothing, so the next one is always worth trying.
            let (error, worded, advances, blocks_provider) = if let Some(reason) = skip_reason {
                let blocks_provider = ChainFailure::of_text(&reason).blocks_provider();
                let worded = skip_failure(&reason);
                (anyhow::anyhow!(reason), worded, true, blocks_provider)
            } else {
                match attempt(&current).and_then(|text| reject_blank(text, &current)) {
                    Ok(text) => {
                        #[cfg(test)]
                        super::observer::attempted(&current.id, None);
                        record_model_success(&current.id);
                        return (current, Ok(text));
                    }
                    Err(error) if is_final(&error) => {
                        release_model_probe(&current.id);
                        let label = current.label(config);
                        let failure = StepFailure::new(error, &current.provider, &label);
                        return (current, Err(failure));
                    }
                    Err(error) => {
                        let failure = ChainFailure::of_error(&error);
                        record_chain_failure(&current.id, &failure);
                        let worded = UserFailure::from_error(&error);
                        let advances = failure.advances_chain();
                        (error, worded, advances, failure.blocks_provider())
                    }
                }
            };
            #[cfg(test)]
            super::observer::attempted(&current.id, Some(&error));
            let failure = worded.at(&current.provider, Some(&current.label(config)));
            attempts.record(&current.id, failure.clone());

            let Some(order) = order.filter(|_| advances) else {
                return (current, Err(StepFailure { failure, error }));
            };
            if blocks_provider {
                blocked_providers.insert(current.provider.clone());
            }
            failed_ids.push(current.id.clone());
            let Some(next) = order.next(
                &current.id,
                &failed_ids,
                &blocked_providers,
                search_enabled,
                config,
            ) else {
                // Every model was tried: report the cause that matters most.
                let failure = attempts.reported().cloned().unwrap_or(failure);
                return (current, Err(StepFailure { failure, error }));
            };
            let next = WalkModel::from(next);
            on_fallback(Fallback {
                from: &current,
                to: &next,
                failure: &failure,
                error: &error,
            });
            current = next;
        }
    }
}

fn reject_blank(text: String, model: &WalkModel) -> anyhow::Result<String> {
    anyhow::ensure!(
        !text.trim().is_empty(),
        "EMPTY_MODEL_RESPONSE:{}",
        model.full_name
    );
    Ok(text)
}

#[cfg(test)]
#[path = "model_walk_tests.rs"]
mod tests;
