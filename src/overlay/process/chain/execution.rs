// --- CHAIN BLOCK EXECUTION ---
// API execution with retry logic for chain processing blocks.

use crate::config::{Config, ProcessingBlock};
use crate::overlay::result::{ChainCancelToken, RefineContext, WINDOW_STATES, update_window_text};
use crate::retry_model_chain::{
    InteractiveRequestWorkload, PresetRetryOrder, RetryChainKind, RetryOrder,
};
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
use super::model_walk::{Fallback, ModelWalk, WalkModel};
use execution_attempt::{AttemptRequest, run_attempt};
use execution_result::{InvalidImage, handle_execution_result};

#[derive(Clone)]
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

/// Tells the step's window why the walk moves on, and to which model.
fn show_fallback(window: Option<HWND>, step: &Fallback<'_>, config: &Config) {
    if let Some(hwnd) = window {
        let next = step.to.label(config);
        let message =
            crate::overlay::utils::retry_message(&config.ui_language, step.failure, &next);
        update_window_text(hwnd, &message);
    }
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
        let chosen = WalkModel {
            id: model_id.to_string(),
            full_name: model_full_name.to_string(),
            provider: provider.to_string(),
        };
        let result = super::audio_route::walk_audio_models(
            block,
            context,
            chosen,
            config,
            |step| show_fallback(my_hwnd, &step, config),
            |block, model, wav| {
                if let Some(hwnd) = my_hwnd {
                    crate::overlay::result::update_model(
                        hwnd,
                        &model.id,
                        &model.full_name,
                        &model.provider,
                    );
                }
                crate::api::audio::execute_audio_block_cancellable(block, wav, cancelled.clone())
            },
            || cancel_token.is_cancelled(),
        );
        if cancel_token.is_cancelled() {
            return None;
        }
        return handle_execution_result(
            result,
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
    let chosen = WalkModel {
        id: model_id.to_string(),
        full_name: model_full_name.to_string(),
        provider: provider.to_string(),
    };
    let retry_order = RetryChainKind::from_block_type(&block.block_type)
        .filter(|_| !crate::model_config::model_is_non_llm(model_id))
        .map(|kind| PresetRetryOrder::new(kind, model_id, config));
    let first = retry_order
        .as_ref()
        .and_then(|order| order.before_chosen(model_id, block.search_enabled, config))
        .map_or(chosen, WalkModel::from);

    let media_bytes = match context {
        RefineContext::Image(bytes) => bytes.len(),
        _ => 0,
    };
    let workload = InteractiveRequestWorkload {
        searches_web: block.search_enabled,
        ..InteractiveRequestWorkload::for_input(
            final_prompt.len().saturating_add(input_text.len()),
            media_bytes,
        )
    };
    let window_shown = Arc::new(Mutex::new(block.block_type != "image"));
    let processing_hwnd_arc = Arc::new(Mutex::new(processing_hwnd_shared));

    let trace = execution_trace::ExecutionTrace::start(block_idx, &first.id);
    let walk = ModelWalk {
        first,
        chosen_id: model_id,
        order: retry_order.as_ref().map(|order| order as &dyn RetryOrder),
        search_enabled: block.search_enabled,
        config,
    };
    let (last_model, res) = walk.run(
        // Never retry after explicit user cancellation.
        |error| cancel_token.is_cancelled() || error.is::<InvalidImage>(),
        |step| {
            trace.fallback(&step.from.id, &step.to.id, &format!("{:#}", step.error));
            if let Ok(mut text) = accumulated.lock() {
                text.clear();
            }
            show_fallback(my_hwnd, &step, config);
        },
        |model| {
            run_attempt(AttemptRequest {
                block,
                is_first_processing_block,
                context,
                groq_key: &groq_key,
                gemini_key: &gemini_key,
                input_text,
                final_prompt,
                model,
                surface_streaming_enabled,
                workload,
                preset_id,
                config,
                accumulated: accumulated.clone(),
                my_hwnd,
                window_shown: window_shown.clone(),
                processing_hwnd: processing_hwnd_arc.clone(),
                cancel_token,
            })
        },
    );

    trace.finish(
        &last_model.id,
        res.as_ref().err().map(|step| step.failure.kind.code()),
    );
    if cancel_token.is_cancelled() {
        return None;
    }
    handle_execution_result(res, my_hwnd, &window_shown, config, preset_id)
}
