// --- CHAIN BLOCK EXECUTION ---
// API execution with retry logic for chain processing blocks.

use crate::config::{Config, ProcessingBlock};
use crate::overlay::result::{ChainCancelToken, RefineContext, WINDOW_STATES, update_window_text};
use crate::retry_model_chain::{
    ChainFailure, InteractiveRequestWorkload, PresetRetryOrder, RetryChainKind,
    claim_model_attempt, preflight_skip_reason, record_chain_failure, record_model_success,
    release_model_probe, skip_failure,
};
use crate::user_failure::UserFailure;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, atomic::AtomicBool};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::visibility::claim_result_reveal;
#[path = "execution_attempt.rs"]
mod execution_attempt;
#[cfg(test)]
#[path = "execution_diagnostic.rs"]
mod execution_diagnostic;
#[path = "execution_result.rs"]
mod execution_result;
#[path = "execution_trace.rs"]
mod execution_trace;
use super::attempt_log::{AttemptLog, StepFailure, model_label};
use execution_attempt::{AttemptRequest, run_attempt};
use execution_result::{InvalidImage, handle_execution_result};

pub struct ExecuteBlockRequest<'a> {
    pub block: &'a ProcessingBlock,
    pub block_idx: usize,
    pub is_first_processing_block: bool,
    pub my_hwnd: Option<HWND>,
    pub input_text: &'a str,
    pub context: &'a RefineContext,
    pub model_id: &'a str,
    pub provider: &'a str,
    pub model_full_name: &'a str,
    pub final_prompt: &'a str,
    pub skip_execution: bool,
    pub config: &'a Config,
    pub preset_id: &'a str,
    pub processing_hwnd_shared: Option<super::ProcessingIndicator>,
    pub cancel_token: &'a Arc<ChainCancelToken>,
}

/// Execute the block's API call and return the result text.
pub fn execute_block(request: ExecuteBlockRequest<'_>) -> Option<String> {
    let ExecuteBlockRequest {
        block,
        block_idx,
        is_first_processing_block,
        my_hwnd,
        input_text,
        context,
        model_id,
        provider,
        model_full_name,
        final_prompt,
        skip_execution,
        config,
        preset_id,
        processing_hwnd_shared,
        cancel_token,
    } = request;
    if block.block_type == "input_adapter" {
        return Some(input_text.to_string());
    }

    if skip_execution {
        if let Some(h) = my_hwnd {
            update_window_text(h, input_text);
        }
        return Some(input_text.to_string());
    }

    if block.block_type == "audio" {
        let cancelled = Arc::new(AtomicBool::new(false));
        cancel_token.register_cancel_flag(&cancelled);
        let result = super::audio_route::execute_audio_branch(block, context, |block, wav| {
            crate::api::audio::execute_audio_block_cancellable(block, wav, cancelled)
        });
        if cancel_token.is_cancelled() {
            return None;
        }
        let model = model_label(model_id, model_full_name, config);
        return handle_execution_result(
            result.map_err(|error| StepFailure::new(error, provider, &model)),
            my_hwnd,
            &Arc::new(Mutex::new(true)),
            config,
            preset_id,
        );
    }

    let groq_key = config.api_key.clone();
    let gemini_key = config.gemini_api_key.clone();

    let surface_streaming_enabled = block.streaming_enabled && block.render_mode != "markdown";

    let accumulated = Arc::new(Mutex::new(String::new()));
    // Retry variables
    let mut current_model_id = model_id.to_string();
    let mut current_provider = provider.to_string();
    let mut current_model_full_name = model_full_name.to_string();
    let mut failed_model_ids: Vec<String> = Vec::new();
    let mut blocked_providers: HashSet<String> = HashSet::new();
    let mut attempts = AttemptLog::new(model_id);
    let retry_chain_kind = RetryChainKind::from_block_type(&block.block_type)
        .filter(|_| !crate::model_config::model_is_non_llm(model_id));
    let retry_order = retry_chain_kind.map(|kind| PresetRetryOrder::new(kind, model_id, config));
    if let Some(first) = retry_order
        .as_ref()
        .and_then(|order| order.before_chosen(model_id, block.search_enabled, config))
    {
        current_model_id = first.id;
        current_provider = first.provider;
        current_model_full_name = first.full_name;
    }

    let media_bytes = match context {
        RefineContext::Image(bytes) => bytes.len(),
        _ => 0,
    };
    let workload = InteractiveRequestWorkload::for_input(
        final_prompt.len().saturating_add(input_text.len()),
        media_bytes,
    );
    let window_shown = Arc::new(Mutex::new(block.block_type != "image"));
    let processing_hwnd_arc = Arc::new(Mutex::new(processing_hwnd_shared));

    let trace = execution_trace::ExecutionTrace::start(block_idx, &current_model_id);
    let _retry_owner =
        crate::api::client::retry_policy::ChainRetryGuard::new(retry_chain_kind.is_some());
    // Retry loop. Each failed attempt is logged with its cause; a skipped or
    // failed model hands over to the next one only when that can help.
    let res = loop {
        let acc_clone = accumulated.clone();
        let window_shown_clone = window_shown.clone();
        let processing_hwnd_clone = processing_hwnd_arc.clone();

        if !failed_model_ids.is_empty()
            && let Ok(mut lock) = acc_clone.lock()
        {
            lock.clear();
        }
        let current_label = model_label(&current_model_id, &current_model_full_name, config);

        // A skipped model sent nothing, so the next one is always worth trying.
        let (error, worded, advances, blocks_provider) = if let Some(skip_reason) =
            retry_order.as_ref().and_then(|_| {
                preflight_skip_reason(
                    &current_model_id,
                    &current_provider,
                    config,
                    &blocked_providers,
                )
                .or_else(|| claim_model_attempt(&current_model_id))
            }) {
            (
                anyhow::anyhow!(skip_reason.clone()),
                skip_failure(&skip_reason),
                true,
                ChainFailure::of_text(&skip_reason).blocks_provider(),
            )
        } else {
            let res_inner = run_attempt(AttemptRequest {
                block,
                is_first_processing_block,
                context,
                groq_key: &groq_key,
                gemini_key: &gemini_key,
                input_text,
                final_prompt,
                model_id: &current_model_id,
                model_full_name: &current_model_full_name,
                provider: &current_provider,
                surface_streaming_enabled,
                workload,
                preset_id,
                config,
                accumulated: acc_clone,
                my_hwnd,
                window_shown: window_shown_clone,
                processing_hwnd: processing_hwnd_clone,
                cancel_token,
            });
            match res_inner {
                Ok(val) => {
                    record_model_success(&current_model_id);
                    break Ok(val);
                }
                // Never retry after explicit user cancellation.
                Err(e) if cancel_token.is_cancelled() || e.is::<InvalidImage>() => {
                    release_model_probe(&current_model_id);
                    break Err(StepFailure::new(e, &current_provider, &current_label));
                }
                Err(e) => {
                    let failure = ChainFailure::of_error(&e);
                    record_chain_failure(&current_model_id, &failure);
                    let worded = UserFailure::from_error(&e);
                    (
                        e,
                        worded,
                        failure.advances_chain(),
                        failure.blocks_provider(),
                    )
                }
            }
        };
        let worded = worded.at(&current_provider, Some(&current_label));
        attempts.record(&current_model_id, worded.clone());

        let Some(order) = retry_order.as_ref().filter(|_| advances) else {
            break Err(StepFailure {
                failure: worded,
                error,
            });
        };
        if blocks_provider {
            blocked_providers.insert(current_provider.clone());
        }
        failed_model_ids.push(current_model_id.clone());
        let Some(next_model) = order.next(
            &current_model_id,
            &failed_model_ids,
            &blocked_providers,
            block.search_enabled,
            config,
        ) else {
            // Every model was tried: report the cause that matters most.
            let failure = attempts.reported().cloned().unwrap_or(worded);
            break Err(StepFailure { failure, error });
        };
        trace.fallback(&current_model_id, &next_model.id, &format!("{error:#}"));
        current_model_id = next_model.id;
        current_provider = next_model.provider;
        current_model_full_name = next_model.full_name;
        if let Some(h) = my_hwnd {
            let next_label = model_label(&current_model_id, &current_model_full_name, config);
            update_window_text(
                h,
                &crate::overlay::utils::retry_message(&config.ui_language, &worded, &next_label),
            );
        }
    };

    trace.finish(
        &current_model_id,
        res.as_ref().err().map(|step| step.failure.kind.code()),
    );
    if cancel_token.is_cancelled() {
        return None;
    }
    handle_execution_result(res, my_hwnd, &window_shown, config, preset_id)
}
