use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};

use crate::api::{TranslateTextRequest, translate_text_streaming};
use crate::overlay::process::chain::{AttemptLog, model_label};
use crate::retry_model_chain::{
    ChainFailure, RetryChainKind, claim_model_attempt, preflight_skip_reason, record_chain_failure,
    record_model_success, release_model_probe, resolve_next_retry_model, skip_failure,
};
use crate::user_failure::UserFailure;

use super::contract::{DetectedTextRegion, TranslationDocument, TranslationRegion};
use super::request::prepare;
use answers::{Answers, Verdict};

mod answers;

pub(super) struct TranslationOutcome {
    pub document: TranslationDocument,
    pub unresolved: Vec<u16>,
    /// Why units stayed unresolved: the most telling cause any model gave.
    pub cause: Option<UserFailure>,
}

impl From<TranslationDocument> for TranslationOutcome {
    fn from(document: TranslationDocument) -> Self {
        Self {
            document,
            unresolved: Vec::new(),
            cause: None,
        }
    }
}

impl TranslationOutcome {
    /// The log line for units left untranslated; badges word it themselves.
    pub(super) fn warning(&self) -> Option<String> {
        (!self.unresolved.is_empty()).then(|| format!(
            "{} text unit(s) could not be translated; original pixels were preserved (units {:?})",
            self.unresolved.len(), self.unresolved
        ))
    }
}

pub(super) struct TranslateInput<'a> {
    pub trace_id: &'a str,
    pub target_language: &'a str,
    pub translation_model: &'a str,
    pub translation_prompt: &'a str,
    pub candidates: &'a [DetectedTextRegion],
    pub scene: &'a [DetectedTextRegion],
    pub prior_translations: &'a [TranslationRegion],
    pub dialogue: &'a [super::request::context::DialogueTurn],
}

pub(super) fn translate<F>(
    input: TranslateInput<'_>,
    cancel: Arc<AtomicBool>,
    mut on_event: F,
) -> Result<TranslationOutcome>
where
    F: FnMut(TranslationRegion),
{
    let TranslateInput {
        trace_id,
        target_language,
        translation_model,
        translation_prompt,
        candidates,
        scene,
        prior_translations,
        dialogue,
    } = input;
    let config = crate::APP
        .lock()
        .map(|app| app.config.clone())
        .map_err(|_| anyhow::anyhow!("app configuration is unavailable"))?;
    let mut failed = Vec::new();
    let mut blocked_providers = HashSet::new();
    let mut answers = Answers::new(candidates);
    let mut attempt_sequence = 0_usize;
    let selected_model = translation_model;
    let mut attempts = AttemptLog::new(selected_model);
    let mut current =
        crate::model_config::get_model_by_id_with_custom(selected_model, &config.custom_models)
            .or_else(|| {
                resolve_next_retry_model(
                    selected_model,
                    &failed,
                    &blocked_providers,
                    RetryChainKind::TextToText,
                    false,
                    &config,
                )
            })
            .ok_or(super::failure::Stage::NoModel)?;

    loop {
        if cancel.load(Ordering::SeqCst) {
            bail!("screen translation was cancelled");
        }
        let pending = answers.pending();
        if let Some(document) = answers.complete() {
            return Ok(document.into());
        }
        let mut prepared = prepare(
            &current,
            target_language,
            translation_prompt,
            &pending,
            if scene.is_empty() { candidates } else { scene },
            prior_translations,
            answers.accepted(),
        )?;
        super::request::context::append_dialogue(&mut prepared.text, dialogue)?;
        super::request::append_copy_review(&mut prepared, &pending, answers.copied())?;
        if !answers.copied().is_empty() {
            crate::log_info!(
                "[ScreenTranslateReview] trace={trace_id} model={} copied_units={} requested_units={}",
                current.id,
                answers.copied().len(),
                pending.len()
            );
        }
        let request_text = &prepared.text;
        let schema = &prepared.schema;
        let request_timeout = crate::retry_model_chain::interactive_request_timeouts(
            &current.id,
            &config,
            crate::retry_model_chain::InteractiveRequestWorkload {
                encoded_request_bytes: request_text.len() as u64,
                expected_response_bytes: pending
                    .iter()
                    .map(|region| {
                        (region.source_text.len() as u64)
                            .saturating_mul(3)
                            .saturating_add(64)
                    })
                    .sum(),
                searches_web: false,
            },
        );
        if let Some(reason) =
            preflight_skip_reason(&current.id, &current.provider, &config, &blocked_providers)
                .or_else(|| {
                    (!crate::api::text::supports_structured_translation(&current.provider))
                        .then(|| format!("STRUCTURED_OUTPUT_UNSUPPORTED:{}", current.provider))
                })
                .or_else(|| claim_model_attempt(&current.id))
        {
            crate::log_info!(
                "[Screen Translate] trace={trace_id} model skipped model={} reason={reason}",
                current.id
            );
            failed.push(current.id.clone());
            if ChainFailure::of_text(&reason).blocks_provider() {
                blocked_providers.insert(current.provider.clone());
            }
            let label = model_label(&current.id, &current.full_name, &config);
            attempts.record(
                &current.id,
                skip_failure(&reason).at(&current.provider, Some(&label)),
            );
        } else {
            // Cooldowns are shared across callers. Failed IDs bound this walk
            // without cutting off the configured chain at an arbitrary count.
            attempt_sequence += 1;
            crate::log_info!(
                "[Screen Translate] trace={trace_id} model attempt model={} provider={}",
                current.id,
                current.provider
            );
            let mut attempt_trace = super::inference_telemetry::AttemptTrace::new(
                trace_id,
                attempt_sequence,
                &current.id,
                &current.full_name,
                &current.provider,
                pending.len(),
            );
            let mut answer = answers.begin(&pending, || {
                let mut excluded = failed.clone();
                excluded.push(current.id.clone());
                resolve_next_retry_model(
                    &current.id,
                    &excluded,
                    &blocked_providers,
                    RetryChainKind::TextToText,
                    false,
                    &config,
                )
                .is_some()
            });
            attempt_trace.request(request_text, schema, target_language);
            let attempt_cancel = Arc::clone(&cancel);
            let transport = translate_text_streaming(
                TranslateTextRequest {
                    groq_api_key: &config.api_key,
                    gemini_api_key: &config.gemini_api_key,
                    text: request_text.clone(),
                    instruction: prepared.instruction.clone(),
                    model: current.full_name.clone(),
                    provider: current.provider.clone(),
                    streaming_enabled: true,
                    use_json_format: true,
                    response_schema: Some(crate::api::text::TranslationSchema::LocallyValidated(
                        schema,
                    )),
                    max_output_tokens: Some(prepared.max_output_tokens),
                    search_enabled: false,
                    search_capability: None,
                    search_tool_enabled_by_default: None,
                    search_label: None,
                    ui_language: &config.ui_language,
                    cancel_token: Some(attempt_cancel),
                    request_timeout: Some(request_timeout),
                    target_language: Some(target_language.to_string()),
                },
                |chunk| {
                    attempt_trace.observe_chunk(chunk);
                    answers.receive(&mut answer, chunk, &mut |region| {
                        attempt_trace.observe_validated_region();
                        on_event(region);
                    });
                },
            );
            attempt_trace.transport_complete();
            attempt_trace.response(&transport);
            let verdict = answers.finish(&mut answer, transport, &mut |region| {
                attempt_trace.observe_validated_region();
                on_event(region);
            });
            let missing = answers.pending().len();
            let close_trace = |trace: super::inference_telemetry::AttemptTrace, outcome: &str| {
                trace.finish(
                    outcome,
                    pending.len() - missing,
                    missing,
                    answer.rejected_count(),
                );
            };
            let (error, healthy) = match verdict {
                Verdict::Complete(document) => {
                    record_model_success(&current.id);
                    crate::log_info!(
                        "[Screen Translate] trace={trace_id} model complete model={} regions={}",
                        current.id,
                        document.regions.len()
                    );
                    close_trace(attempt_trace, "complete");
                    return Ok(document.into());
                }
                Verdict::Incomplete { error, healthy } => (error, healthy),
            };
            if cancel.load(Ordering::SeqCst) {
                close_trace(attempt_trace, "cancelled");
                release_model_probe(&current.id);
                bail!("screen translation was cancelled");
            }
            let chain_failure = ChainFailure::of_error(&error);
            if healthy {
                release_model_probe(&current.id);
            } else {
                record_chain_failure(&current.id, &chain_failure);
            }
            if chain_failure.blocks_provider() {
                blocked_providers.insert(current.provider.clone());
            }
            let label = model_label(&current.id, &current.full_name, &config);
            attempts.record(
                &current.id,
                UserFailure::from_error(&error).at(&current.provider, Some(&label)),
            );
            failed.push(current.id.clone());
            crate::log_info!(
                "[Screen Translate] trace={trace_id} text model failed model={} reason={error:#}",
                current.id
            );
            close_trace(attempt_trace, "failed");
            if let Some(outcome) = answers.settle_review(&answer, &mut on_event) {
                return Ok(outcome);
            }
        }
        let Some(next) = resolve_next_retry_model(
            &current.id,
            &failed,
            &blocked_providers,
            RetryChainKind::TextToText,
            false,
            &config,
        ) else {
            let mut outcome = answers.give_up(&mut on_event);
            if !outcome.unresolved.is_empty() {
                outcome.cause = attempts.reported().cloned();
            }
            return Ok(outcome);
        };
        current = next;
    }
}

#[cfg(test)]
#[path = "inference_tests.rs"]
mod tests;
