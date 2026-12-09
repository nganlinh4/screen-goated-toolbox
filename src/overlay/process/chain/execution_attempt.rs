//! One request of a chain step to one model: text or image, streamed into
//! the step's window as it arrives.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNA, ShowWindow};

use super::execution_result::decode_image;
use crate::api::{
    TranslateImageRequest, TranslateTextRequest, translate_image_streaming,
    translate_text_streaming,
};
use crate::config::{Config, ProcessingBlock};
use crate::gui::settings_ui::get_localized_preset_name;
use crate::overlay::result::{ChainCancelToken, RefineContext, WINDOW_STATES, update_window_text};
use crate::retry_model_chain::{InteractiveRequestWorkload, interactive_request_timeouts};

pub(super) struct AttemptRequest<'a> {
    pub(super) block: &'a ProcessingBlock,
    pub(super) is_first_processing_block: bool,
    pub(super) context: &'a RefineContext,
    pub(super) groq_key: &'a str,
    pub(super) gemini_key: &'a str,
    pub(super) input_text: &'a str,
    pub(super) final_prompt: &'a str,
    pub(super) model_id: &'a str,
    pub(super) model_full_name: &'a str,
    pub(super) provider: &'a str,
    pub(super) surface_streaming_enabled: bool,
    pub(super) workload: InteractiveRequestWorkload,
    pub(super) preset_id: &'a str,
    pub(super) config: &'a Config,
    pub(super) accumulated: Arc<Mutex<String>>,
    pub(super) my_hwnd: Option<HWND>,
    pub(super) window_shown: Arc<Mutex<bool>>,
    pub(super) processing_hwnd: Arc<Mutex<Option<super::super::ProcessingIndicator>>>,
    pub(super) cancel_token: &'a Arc<ChainCancelToken>,
}

/// One request to one model; an empty answer counts as a failure.
pub(super) fn run_attempt(request: AttemptRequest<'_>) -> anyhow::Result<String> {
    let AttemptRequest {
        block,
        is_first_processing_block,
        context,
        groq_key,
        gemini_key,
        input_text,
        final_prompt,
        model_id,
        model_full_name,
        provider,
        surface_streaming_enabled,
        workload,
        preset_id,
        config,
        accumulated,
        my_hwnd,
        window_shown,
        processing_hwnd,
        cancel_token,
    } = request;
    let streaming_enabled =
        crate::api::endpoint_supports_progress_streaming(provider, model_full_name);
    if let Some(hwnd) = my_hwnd {
        crate::overlay::result::update_model(hwnd, model_id, model_full_name, provider);
    }
    let request_timeout = Some(interactive_request_timeouts(model_id, config, workload));
    let result = if is_first_processing_block
        && block.block_type == "image"
        && matches!(context, RefineContext::Image(_))
    {
        execute_image_block(ExecuteImageBlockRequest {
            context,
            groq_key,
            gemini_key,
            final_prompt,
            model_full_name,
            provider,
            streaming_enabled,
            request_timeout,
            accumulated,
            my_hwnd: my_hwnd.filter(|_| surface_streaming_enabled),
            window_shown,
            processing_hwnd,
            cancel_token,
        })
    } else {
        let model =
            crate::model_config::get_model_by_id_with_custom(model_id, &config.custom_models);
        execute_text_block(ExecuteTextBlockRequest {
            input_text,
            groq_key,
            gemini_key,
            final_prompt,
            target_language: gtx_target_language(block),
            model_full_name,
            provider,
            streaming_enabled,
            search_enabled: block.search_enabled,
            search_capability: model
                .as_ref()
                .is_some_and(crate::model_config::model_supports_text_search),
            search_tool_enabled_by_default: model
                .as_ref()
                .is_some_and(|model| model.search_tool_enabled_by_default),
            request_timeout,
            preset_id,
            config,
            accumulated,
            my_hwnd: my_hwnd.filter(|_| surface_streaming_enabled),
            cancel_token,
        })
    };
    match result {
        Ok(value) if value.trim().is_empty() => {
            Err(anyhow::anyhow!("EMPTY_MODEL_RESPONSE:{model_full_name}"))
        }
        other => other,
    }
}

/// Execute an image processing block.
struct ExecuteImageBlockRequest<'a> {
    context: &'a RefineContext,
    groq_key: &'a str,
    gemini_key: &'a str,
    final_prompt: &'a str,
    model_full_name: &'a str,
    provider: &'a str,
    streaming_enabled: bool,
    request_timeout: Option<crate::api::client::RequestTimeouts>,
    accumulated: Arc<Mutex<String>>,
    my_hwnd: Option<HWND>,
    window_shown: Arc<Mutex<bool>>,
    processing_hwnd: Arc<Mutex<Option<super::super::ProcessingIndicator>>>,
    cancel_token: &'a Arc<ChainCancelToken>,
}

fn execute_image_block(request: ExecuteImageBlockRequest<'_>) -> anyhow::Result<String> {
    let ExecuteImageBlockRequest {
        context,
        groq_key,
        gemini_key,
        final_prompt,
        model_full_name,
        provider,
        streaming_enabled,
        request_timeout,
        accumulated,
        my_hwnd,
        window_shown,
        processing_hwnd,
        cancel_token,
    } = request;
    if let RefineContext::Image(img_data) = context {
        let img = decode_image(img_data)?;

        // Bridge: chain token → API-level AtomicBool
        let api_cancel = Arc::new(AtomicBool::new(false));
        let api_cancel_cb = api_cancel.clone();
        let chain_token_cb = cancel_token.clone();

        translate_image_streaming(
            TranslateImageRequest {
                groq_api_key: groq_key,
                gemini_api_key: gemini_key,
                prompt: final_prompt.to_string(),
                model: model_full_name.to_string(),
                provider: provider.to_string(),
                image: img,
                original_bytes: Some(img_data.clone()),
                streaming_enabled,
                response_schema: None,
                cancel_token: Some(api_cancel),
                request_timeout,
            },
            move |chunk| {
                if chain_token_cb.is_cancelled() {
                    api_cancel_cb.store(true, Ordering::SeqCst);
                    return;
                }
                handle_streaming_chunk(
                    chunk,
                    &accumulated,
                    my_hwnd,
                    &window_shown,
                    &processing_hwnd,
                );
            },
        )
    } else {
        Err(anyhow::anyhow!("Missing image context"))
    }
}

/// Execute a text processing block.
struct ExecuteTextBlockRequest<'a> {
    input_text: &'a str,
    groq_key: &'a str,
    gemini_key: &'a str,
    final_prompt: &'a str,
    target_language: Option<String>,
    model_full_name: &'a str,
    provider: &'a str,
    streaming_enabled: bool,
    search_enabled: bool,
    search_capability: bool,
    search_tool_enabled_by_default: bool,
    request_timeout: Option<crate::api::client::RequestTimeouts>,
    preset_id: &'a str,
    config: &'a Config,
    accumulated: Arc<Mutex<String>>,
    my_hwnd: Option<HWND>,
    cancel_token: &'a Arc<ChainCancelToken>,
}

fn execute_text_block(request: ExecuteTextBlockRequest<'_>) -> anyhow::Result<String> {
    let ExecuteTextBlockRequest {
        input_text,
        groq_key,
        gemini_key,
        final_prompt,
        target_language,
        model_full_name,
        provider,
        streaming_enabled,
        search_enabled,
        search_capability,
        search_tool_enabled_by_default,
        request_timeout,
        preset_id,
        config,
        accumulated,
        my_hwnd,
        cancel_token,
    } = request;
    let search_label = Some(get_localized_preset_name(preset_id, &config.ui_language));

    // Bridge: chain token → API-level AtomicBool
    let api_cancel = Arc::new(AtomicBool::new(false));
    let api_cancel_cb = api_cancel.clone();
    let chain_token_cb = cancel_token.clone();

    translate_text_streaming(
        TranslateTextRequest {
            max_output_tokens: None,
            search_enabled,
            search_capability: Some(search_capability),
            search_tool_enabled_by_default: Some(search_tool_enabled_by_default),
            groq_api_key: groq_key,
            gemini_api_key: gemini_key,
            text: input_text.to_string(),
            instruction: final_prompt.to_string(),
            model: model_full_name.to_string(),
            provider: provider.to_string(),
            streaming_enabled,
            use_json_format: false,
            response_schema: None,
            search_label,
            ui_language: &config.ui_language,
            cancel_token: Some(api_cancel),
            request_timeout,
            target_language,
        },
        move |chunk| {
            if chain_token_cb.is_cancelled() {
                api_cancel_cb.store(true, Ordering::SeqCst);
                return;
            }

            let mut t = accumulated.lock().unwrap();
            if let Some(wiped) = chunk.strip_prefix(crate::api::WIPE_SIGNAL) {
                t.clear();
                t.push_str(wiped);
            } else {
                t.push_str(chunk);
            }

            if let Some(h) = my_hwnd {
                crate::overlay::result::latency::mark_window(h, "provider_first_output");
                {
                    let mut s = WINDOW_STATES.lock().unwrap();
                    if let Some(st) = s.get_mut(&(h.0 as isize)) {
                        st.is_refining = false;
                    }
                }
                update_window_text(h, &t);
            }
        },
    )
}

fn gtx_target_language(block: &ProcessingBlock) -> Option<String> {
    block
        .language_vars
        .get("language1")
        .or_else(|| block.language_vars.get("language"))
        .or_else(|| {
            if block.selected_language.trim().is_empty() {
                None
            } else {
                Some(&block.selected_language)
            }
        })
        .map(|lang| lang.trim().to_string())
        .filter(|lang| !lang.is_empty())
}

/// Handle a streaming chunk for image blocks.
fn handle_streaming_chunk(
    chunk: &str,
    accumulated: &Arc<Mutex<String>>,
    my_hwnd: Option<HWND>,
    window_shown: &Arc<Mutex<bool>>,
    processing_hwnd: &Arc<Mutex<Option<super::super::ProcessingIndicator>>>,
) {
    let mut t = accumulated.lock().unwrap();
    if let Some(wiped) = chunk.strip_prefix(crate::api::WIPE_SIGNAL) {
        t.clear();
        t.push_str(wiped);
    } else {
        t.push_str(chunk);
    }

    if let Some(h) = my_hwnd {
        crate::overlay::result::latency::mark_window(h, "provider_first_output");
        // Show window on first chunk for image blocks
        {
            let mut shown = window_shown.lock().unwrap();
            if !*shown {
                *shown = true;
                unsafe {
                    let _ = ShowWindow(h, SW_SHOWNA);
                }
                let mut proc_hwnd = processing_hwnd.lock().unwrap();
                if let Some(ph) = proc_hwnd.take() {
                    ph.close();
                }
            }
        }
        {
            let mut s = WINDOW_STATES.lock().unwrap();
            if let Some(st) = s.get_mut(&(h.0 as isize)) {
                st.is_refining = false;
            }
        }
        update_window_text(h, &t);
    }
}
