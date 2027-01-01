//! Refines a shown result: the text and the user's instruction go to the model that
//! wrote the text, then along the retry chain when that model fails or stays silent.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use anyhow::Result;
use image::RgbaImage;

use crate::api::client::RequestTimeouts;
use crate::api::{
    TranslateImageRequest, TranslateTextRequest, WIPE_SIGNAL, translate_image_streaming,
    translate_text_streaming,
};
use crate::config::Config;
use crate::model_config::{
    ModelConfig, ModelType, get_model_by_id_with_custom, model_is_non_llm,
    model_supports_text_search,
};
use crate::overlay::process::chain::{ModelWalk, StepFailure, WalkModel};
use crate::overlay::result::RefineContext;
use crate::retry_model_chain::{
    InteractiveRequestWorkload, PresetRetryOrder, RetryChainKind, interactive_request_timeouts,
    resolve_next_configured_model,
};

pub(crate) struct RefineTextRequest<'a> {
    pub config: &'a Config,
    pub context: &'a RefineContext,
    pub previous_text: &'a str,
    pub user_prompt: &'a str,
    pub original_model_id: &'a str,
    /// Show the answer while it arrives instead of only once it is complete.
    pub streaming_enabled: bool,
    pub cancel_token: Arc<AtomicBool>,
    pub on_model_selected: &'a mut dyn FnMut(&WalkModel),
}

/// One request to one model.
struct Attempt<'a> {
    config: &'a Config,
    model: &'a WalkModel,
    prompt: &'a str,
    /// The picture the refined text describes, encoded and decoded.
    image: Option<(&'a std::sync::Arc<[u8]>, &'a RgbaImage)>,
    timeouts: RequestTimeouts,
    cancel_token: &'a Arc<AtomicBool>,
}

pub(crate) fn refine_text_streaming(
    request: RefineTextRequest<'_>,
    on_chunk: impl FnMut(&str),
) -> Result<String, StepFailure> {
    refine_with(request, on_chunk, send)
}

fn refine_with(
    request: RefineTextRequest<'_>,
    on_chunk: impl FnMut(&str),
    mut send: impl FnMut(Attempt<'_>, &mut dyn FnMut(&str)) -> Result<String>,
) -> Result<String, StepFailure> {
    let RefineTextRequest {
        config,
        context,
        previous_text,
        user_prompt,
        original_model_id,
        streaming_enabled,
        cancel_token,
        on_model_selected,
    } = request;
    let (kind, first) = first_model(original_model_id, context, config)
        .map_err(|error| StepFailure::new(error, "", original_model_id))?;
    // A broken picture is not the fault of any model, so it is checked first.
    let decoded = match context {
        RefineContext::Image(bytes) if kind == RetryChainKind::ImageToText => {
            let decoded = crate::image_decode::load_from_memory(bytes)
                .map_err(|error| StepFailure::new(error, &first.provider, &first.label(config)))?;
            Some((bytes, decoded.to_rgba8()))
        }
        _ => None,
    };
    let image = decoded.as_ref().map(|(bytes, decoded)| (*bytes, decoded));
    let prompt = format!(
        "Content:\n{previous_text}\n\nInstruction:\n{user_prompt}\n\nOutput ONLY the result."
    );
    let workload = InteractiveRequestWorkload::for_input(
        prompt.len(),
        image.map_or(0, |(bytes, _)| bytes.len()),
    );
    let order = PresetRetryOrder::new(kind, &first.id, config);
    let walk = ModelWalk {
        first: first.clone(),
        chosen_id: &first.id,
        order: Some(&order),
        search_enabled: false,
        config,
    };

    let on_chunk = RefCell::new(on_chunk);
    // The window still shows the retry notice or a broken-off answer.
    let replaces_shown_text = Cell::new(false);
    let (_, answer) = walk.run(
        |_| cancel_token.load(Ordering::SeqCst),
        |step| {
            crate::log_info!(
                "[Refine] fallback_from={:?} fallback_to={:?} reason={:?}",
                step.from.id,
                step.to.id,
                step.failure.kind.code()
            );
            let next = step.to.label(config);
            let notice =
                crate::overlay::utils::retry_message(&config.ui_language, step.failure, &next);
            on_chunk.borrow_mut()(&format!("{WIPE_SIGNAL}{notice}"));
            replaces_shown_text.set(true);
        },
        |model| {
            on_model_selected(model);
            let attempt = Attempt {
                config,
                model,
                prompt: &prompt,
                image,
                timeouts: interactive_request_timeouts(&model.id, config, workload),
                cancel_token: &cancel_token,
            };
            send(attempt, &mut |chunk| {
                if !streaming_enabled {
                    return;
                }
                let mut show = on_chunk.borrow_mut();
                if replaces_shown_text.take() && !chunk.starts_with(WIPE_SIGNAL) {
                    show(&format!("{WIPE_SIGNAL}{chunk}"));
                } else {
                    show(chunk);
                }
            })
        },
    );
    answer
}

/// The model that wrote the text when it can refine it: a text model, or a vision
/// model together with its picture. Any other result goes to the text chain.
fn first_model(
    original_id: &str,
    context: &RefineContext,
    config: &Config,
) -> Result<(RetryChainKind, WalkModel)> {
    let original = get_model_by_id_with_custom(original_id, &config.custom_models);
    anyhow::ensure!(
        original.is_some() || original_id.trim().is_empty(),
        "MODEL_UNAVAILABLE:{original_id}"
    );
    if let Some(model) = original.filter(|model| !model_is_non_llm(&model.id)) {
        match (&model.model_type, context) {
            (ModelType::Text, _) => return Ok((RetryChainKind::TextToText, model.into())),
            (ModelType::Vision, RefineContext::Image(_)) => {
                return Ok((RetryChainKind::ImageToText, model.into()));
            }
            _ => {}
        }
    }
    preferred_text_model(config)
        .map(|model| (RetryChainKind::TextToText, model.into()))
        .ok_or_else(|| anyhow::anyhow!("MODEL_UNAVAILABLE:{original_id}"))
}

/// The first usable model of the text chain, or its first text model when none is
/// usable, so that the walk can report what is missing.
fn preferred_text_model(config: &Config) -> Option<ModelConfig> {
    let kind = RetryChainKind::TextToText;
    resolve_next_configured_model("", &[], &HashSet::new(), kind, false, config).or_else(|| {
        kind.effective_chain(config)
            .iter()
            .filter_map(|id| get_model_by_id_with_custom(id, &config.custom_models))
            .find(|model| model.model_type == ModelType::Text && !model_is_non_llm(&model.id))
    })
}

fn send(attempt: Attempt<'_>, on_chunk: &mut dyn FnMut(&str)) -> Result<String> {
    let Attempt {
        config,
        model,
        prompt,
        image,
        timeouts,
        cancel_token,
    } = attempt;
    // Streamed whenever the endpoint can, so that a silent model is noticed early
    // and a long answer is never cut off by the limit for a complete reply.
    let streaming_enabled =
        crate::api::endpoint_supports_progress_streaming(&model.provider, &model.full_name);
    if let Some((bytes, decoded)) = image {
        return translate_image_streaming(
            TranslateImageRequest {
                groq_api_key: &config.api_key,
                gemini_api_key: &config.gemini_api_key,
                prompt: prompt.to_string(),
                model: model.full_name.clone(),
                provider: model.provider.clone(),
                image: decoded.clone(),
                original_bytes: Some(bytes.clone()),
                streaming_enabled,
                response_schema: None,
                cancel_token: Some(cancel_token.clone()),
                request_timeout: Some(timeouts),
            },
            on_chunk,
        );
    }
    let catalog_model = get_model_by_id_with_custom(&model.id, &config.custom_models);
    translate_text_streaming(
        TranslateTextRequest {
            groq_api_key: &config.api_key,
            gemini_api_key: &config.gemini_api_key,
            // The prompt already names its content and instruction.
            text: prompt.to_string(),
            instruction: String::new(),
            model: model.full_name.clone(),
            provider: model.provider.clone(),
            streaming_enabled,
            use_json_format: false,
            response_schema: None,
            max_output_tokens: None,
            search_enabled: false,
            search_capability: Some(
                catalog_model
                    .as_ref()
                    .is_some_and(model_supports_text_search),
            ),
            search_tool_enabled_by_default: Some(
                catalog_model.is_some_and(|model| model.search_tool_enabled_by_default),
            ),
            search_label: None,
            ui_language: &config.ui_language,
            cancel_token: Some(cancel_token.clone()),
            request_timeout: Some(timeouts),
            target_language: None,
        },
        on_chunk,
    )
}

#[cfg(test)]
mod tests;
