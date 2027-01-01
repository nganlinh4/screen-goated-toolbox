use std::time::Duration;

use super::*;
use crate::config::types::{CustomModelDefinition, CustomModelType};
use crate::user_failure::FailureKind;

const SILENT: &str = "timeout: receive body";
const QR_MODEL: &str = "qrserver-qr-scanner-vision";

fn custom(id: &str, provider: &str, model_type: CustomModelType) -> CustomModelDefinition {
    CustomModelDefinition {
        id: id.into(),
        provider: provider.into(),
        full_name: format!("api-{id}"),
        model_type,
        ..Default::default()
    }
}

/// Local models only, so no saved or environment key can change the order.
fn config(text: &[&str], vision: &[&str]) -> Config {
    let mut config = Config {
        use_groq: false,
        use_gemini: false,
        use_openrouter: false,
        use_nvidia: false,
        use_ollama: true,
        ui_language: "en".into(),
        ..Default::default()
    };
    let owned = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect();
    config.adaptive_model_priority.text_to_text = false;
    // The chain would otherwise go on to a built-in model that needs no key.
    config
        .adaptive_model_priority
        .text_to_text_overrides
        .excluded = crate::model_config::get_all_models()
        .iter()
        .map(|model| model.id.clone())
        .collect();
    config.adaptive_model_priority.image_to_text = false;
    config.model_priority_chains.text_to_text = owned(text);
    config.model_priority_chains.image_to_text = owned(vision);
    let text = text.iter().map(|id| (id, CustomModelType::Text));
    let vision = vision.iter().map(|id| (id, CustomModelType::Vision));
    config.custom_models = text
        .chain(vision)
        .map(|(id, model_type)| custom(id, "ollama", model_type))
        .collect();
    config
}

fn picture() -> RefineContext {
    let mut encoded = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(1, 1)
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    RefineContext::Image(encoded.into_inner().into())
}

#[derive(Debug, PartialEq)]
struct Sent {
    model: String,
    prompt: String,
    has_picture: bool,
}

struct Refined {
    result: Result<String, StepFailure>,
    sent: Vec<Sent>,
    badges: Vec<String>,
    shown: Vec<String>,
}

/// Each reply streams its first text and then ends with its second.
type Reply<'a> = (&'a str, Result<&'a str, &'a str>);

fn refine(
    config: &Config,
    context: &RefineContext,
    original: &str,
    streaming_enabled: bool,
    replies: &[Reply<'_>],
) -> Refined {
    let (mut sent, mut badges, mut shown) = (Vec::new(), Vec::new(), Vec::new());
    let result = refine_with(
        RefineTextRequest {
            config,
            context,
            previous_text: "PREVIOUS",
            user_prompt: "shorter",
            original_model_id: original,
            streaming_enabled,
            cancel_token: Arc::default(),
            on_model_selected: &mut |model| badges.push(model.id.clone()),
        },
        |chunk| shown.push(chunk.to_string()),
        |attempt, on_chunk| {
            assert!(attempt.timeouts.first_token <= Duration::from_secs(8));
            sent.push(Sent {
                model: attempt.model.id.clone(),
                prompt: attempt.prompt.to_string(),
                has_picture: attempt.image.is_some(),
            });
            let (streamed, end) = replies[sent.len() - 1];
            on_chunk(streamed);
            end.map(str::to_string)
                .map_err(|error| anyhow::anyhow!(error.to_string()))
        },
    );
    Refined {
        result,
        sent,
        badges,
        shown,
    }
}

#[test]
fn a_silent_model_hands_the_refinement_to_the_text_chain() {
    let config = config(&["refine-silent", "refine-next"], &[]);
    let replies = [("half an ans", Err(SILENT)), ("full", Ok("full answer"))];
    let refined = refine(
        &config,
        &RefineContext::None,
        "refine-silent",
        true,
        &replies,
    );

    assert_eq!(refined.result.unwrap(), "full answer");
    assert_eq!(refined.badges, ["refine-silent", "refine-next"]);
    assert_eq!(refined.sent[0].prompt, refined.sent[1].prompt);
    assert_eq!(
        refined.sent[0].prompt,
        "Content:\nPREVIOUS\n\nInstruction:\nshorter\n\nOutput ONLY the result."
    );
    // The notice replaces the broken-off answer, and the new answer the notice.
    assert_eq!(refined.shown.len(), 3);
    assert_eq!(refined.shown[0], "half an ans");
    assert!(refined.shown[1].starts_with(WIPE_SIGNAL));
    assert_eq!(refined.shown[2], format!("{WIPE_SIGNAL}full"));
}

#[test]
fn a_result_without_streaming_shows_no_partial_answer() {
    let config = config(&["refine-unstreamed"], &[]);
    let replies = [("partial", Ok("complete"))];
    let refined = refine(
        &config,
        &RefineContext::None,
        "refine-unstreamed",
        false,
        &replies,
    );
    assert_eq!(refined.result.unwrap(), "complete");
    assert!(refined.shown.is_empty());
}

#[test]
fn a_vision_result_keeps_its_picture_along_the_image_chain() {
    let config = config(
        &["refine-text"],
        &["refine-vision-silent", "refine-vision-next"],
    );
    let replies = [("", Err(SILENT)), ("", Ok("answer"))];
    let refined = refine(&config, &picture(), "refine-vision-silent", true, &replies);
    assert_eq!(refined.result.unwrap(), "answer");
    assert_eq!(
        refined.badges,
        ["refine-vision-silent", "refine-vision-next"]
    );
    assert!(refined.sent.iter().all(|sent| sent.has_picture));
}

#[test]
fn results_no_language_model_can_continue_start_with_the_text_chain() {
    let config = config(&["refine-chain-first"], &["refine-vision-unused"]);
    let audio = "google-gemini-3-5-transcribe-audio";
    for (context, original) in [
        (RefineContext::Image(vec![1, 2, 3].into()), QR_MODEL),
        (RefineContext::Audio(Vec::new().into()), audio),
        (RefineContext::None, "refine-vision-unused"),
        (RefineContext::None, ""),
    ] {
        let refined = refine(&config, &context, original, true, &[("", Ok("answer"))]);
        assert_eq!(refined.result.unwrap(), "answer", "{original}");
        assert_eq!(refined.badges, ["refine-chain-first"], "{original}");
        assert!(!refined.sent[0].has_picture, "{original}");
    }
}

#[test]
fn an_unknown_model_or_a_broken_picture_is_never_sent_anywhere() {
    let config = config(&["refine-not-asked"], &["refine-vision-not-asked"]);
    let unknown = refine(&config, &RefineContext::None, "unresolved-model", true, &[]);
    assert!(unknown.sent.is_empty() && unknown.badges.is_empty());
    assert_eq!(
        unknown.result.unwrap_err().failure.kind,
        FailureKind::ModelUnavailable
    );

    let broken = RefineContext::Image(vec![1, 2, 3].into());
    let broken = refine(&config, &broken, "refine-vision-not-asked", true, &[]);
    assert!(broken.sent.is_empty() && broken.result.is_err());
}

#[test]
fn disabled_and_unsupported_providers_are_never_asked() {
    let mut config = config(&[], &[]);
    config.use_ollama = false;
    config.custom_models = vec![
        custom("refine-disabled", "ollama", CustomModelType::Text),
        custom("refine-future", "future-provider", CustomModelType::Text),
    ];
    for original in ["refine-disabled", "refine-future"] {
        let refined = refine(&config, &RefineContext::None, original, true, &[]);
        assert!(refined.sent.is_empty(), "{original}");
        assert!(refined.result.is_err(), "{original}");
    }
}

#[test]
fn unsupported_vision_provider_does_not_fall_through_to_groq() {
    let result = translate_image_streaming(
        TranslateImageRequest {
            groq_api_key: "unused",
            gemini_api_key: "",
            prompt: "private content".into(),
            model: "model".into(),
            provider: "future-provider".into(),
            image: RgbaImage::new(1, 1),
            original_bytes: None,
            streaming_enabled: false,
            response_schema: None,
            cancel_token: None,
            request_timeout: None,
        },
        |_| {},
    );
    let error = result.unwrap_err().to_string();
    assert!(error.contains("Unsupported vision provider"));
}
