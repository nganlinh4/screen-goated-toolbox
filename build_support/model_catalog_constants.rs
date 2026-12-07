//! The catalog's named constants and default model ids, emitted as Rust.

use super::{manifest_string, rust_string};

pub(super) fn push_constants(
    lines: &mut Vec<String>,
    constants: &serde_json::Map<String, serde_json::Value>,
    defaults: &serde_json::Map<String, serde_json::Value>,
) {
    let constant_mappings = [
        ("DEFAULT_IMAGE_MODEL_ID", "default_image_model_id"),
        ("DEFAULT_TEXT_MODEL_ID", "default_text_model_id"),
        ("GEMINI_EMBEDDING_API_MODEL", "gemini_embedding_api_model"),
        ("GEMINI_LIVE_API_MODEL_2_5", "gemini_live_api_model_2_5"),
        ("GEMINI_LIVE_API_MODEL_3_1", "gemini_live_api_model_3_1"),
        ("CONTROL_LIVE_API_MODEL", "control_live_api_model"),
        (
            "GEMINI_LIVE_TRANSLATE_MODEL_ID",
            "gemini_live_translate_model_id",
        ),
        (
            "GEMINI_LIVE_TRANSLATE_API_MODEL",
            "gemini_live_translate_api_model",
        ),
        (
            "GEMINI_TRANSCRIBE_BATCH_API_MODEL",
            "gemini_transcribe_batch_api_model",
        ),
        (
            "REALTIME_TRANSLATION_MODEL_LLM",
            "realtime_translation_model_llm",
        ),
        (
            "REALTIME_TRANSLATION_MODEL_GTX",
            "realtime_translation_model_gtx",
        ),
    ];

    // Constants only some builds consume. Features use role constants such as
    // CONTROL_LIVE_API_MODEL; the main app resolves Live Translate endpoints
    // from the selected row, and only the recorder worker pins the default.
    let constant_cfgs = [
        (
            "GEMINI_LIVE_API_MODEL_3_1",
            "all(test, not(feature = \"recorder-worker\"))",
        ),
        (
            "CONTROL_LIVE_API_MODEL",
            "not(feature = \"recorder-worker\")",
        ),
        (
            "GEMINI_LIVE_TRANSLATE_API_MODEL",
            "any(test, feature = \"recorder-worker\")",
        ),
    ];
    for (const_name, manifest_key) in constant_mappings {
        let value = manifest_string(constants, manifest_key);
        if let Some((_, cfg)) = constant_cfgs.iter().find(|(name, _)| *name == const_name) {
            lines.push(format!("#[cfg({cfg})]"));
        }
        lines.push(format!(
            "pub const {const_name}: &str = {};",
            rust_string(value)
        ));
    }

    let vision_limit = match &constants["default_vision_max_output_tokens"] {
        serde_json::Value::Null => "None".to_string(),
        value => format!(
            "Some({})",
            value
                .as_u64()
                .filter(|n| (1..=i32::MAX as u64).contains(n))
                .expect("invalid default vision output limit")
        ),
    };
    lines.push(format!(
        "pub const DEFAULT_VISION_MAX_OUTPUT_TOKENS: Option<u32> = {vision_limit};"
    ));
    lines.push(format!(
        "pub const DEFAULT_GEMINI_LIVE_TTS_MODEL: &str = {};",
        rust_string(manifest_string(defaults, "tts_gemini_live_model"))
    ));
    lines.push(format!(
        "pub const DEFAULT_REALTIME_TRANSCRIPTION_MODEL: &str = {};",
        rust_string(manifest_string(defaults, "realtime_transcription_model"))
    ));
    lines.push(String::new());
}
