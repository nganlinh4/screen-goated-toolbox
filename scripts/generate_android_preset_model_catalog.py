#!/usr/bin/env python3

from __future__ import annotations

import argparse
import json
from pathlib import Path

import preset_catalog
from model_catalog_validation import validate_manifest

PROVIDER_MAP = {
    "google": "GOOGLE",
    "groq": "GROQ",
    "openrouter": "OPENROUTER",
    "nvidia": "NVIDIA",
    "google-gtx": "GOOGLE_GTX",
    "gemini-live": "GEMINI_LIVE",
    "ollama": "OLLAMA",
    "qrserver": "QRSERVER",
    "taalas": "TAALAS",
}

MODEL_TYPE_MAP = {
    "Text": "TEXT",
    "Vision": "VISION",
    "Audio": "AUDIO",
}

REASONING_POLICY_MAP = {
    "not-applicable": "NOT_APPLICABLE",
    "gemini-disabled": "GEMINI_DISABLED",
    "gemini-minimal": "GEMINI_MINIMAL",
    "gemini-low": "GEMINI_LOW",
    "openai-none": "OPENAI_NONE",
    "openai-low": "OPENAI_LOW",
    "live-profile": "LIVE_PROFILE",
}

VISION_INPUT_ORDER_MAP = {
    "text-first": "TEXT_FIRST",
    "image-first": "IMAGE_FIRST",
}

VISION_MEDIA_RESOLUTION_MAP = {
    "provider-default": "PROVIDER_DEFAULT",
}

VISION_SAMPLING_POLICY_MAP = {
    "provider-default": "PROVIDER_DEFAULT",
    "qwen3-groq-non-thinking": "QWEN3_GROQ_NON_THINKING",
}

STRUCTURED_OUTPUT_POLICY_MAP = {
    "unsupported": "UNSUPPORTED",
    "prompt-only": "PROMPT_ONLY",
    "json-object": "JSON_OBJECT",
    "strict-json-schema": "STRICT_JSON_SCHEMA",
}


def kotlin_string(value: str) -> str:
    escaped = (
        value.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("$", "\\$")
        .replace("\n", "\\n")
    )
    return f'"{escaped}"'


def localized_model_name(
    model: dict,
    profile: dict,
    variants: dict[str, dict],
    language: str,
) -> str:
    name = profile[f"name_{language}"]
    variant_key = model.get("presentation_variant")
    if variant_key is not None:
        name += variants[variant_key][f"suffix_{language}"]
    return name


def load_manifest(manifest_path: Path) -> dict:
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    validate_manifest(manifest)
    return manifest


def android_model_ids(manifest: dict) -> set[str]:
    return {
        model["id"]
        for model in manifest["models"]
        if model["enabled"] and model["provider"] in PROVIDER_MAP
    }


def generate_preset_kotlin(manifest: dict, output_path: Path) -> None:
    constants = manifest["constants"]
    provider_defaults = manifest["provider_defaults"]
    priority_chains = manifest["priority_chains"]
    feature_model_chains = manifest["feature_model_chains"]
    non_llm_ids = set(manifest["non_llm_ids"])
    presentation_variants = manifest["presentation_variants"]

    lines: list[str] = [
        "package dev.screengoated.toolbox.mobile.preset",
        "",
        "// Generated from catalog/model_catalog.json. Do not edit by hand.",
        "internal object GeneratedPresetModelCatalogData {",
        "    val models: List<PresetModelDescriptor> = listOf(",
    ]

    for model in manifest["models"]:
        provider = model["provider"]
        model_type = model["model_type"]
        if provider not in PROVIDER_MAP:
            continue  # Android has no such provider (e.g. a reader that runs on Windows)
        if model_type not in MODEL_TYPE_MAP:
            raise SystemExit(f"Unknown model type mapping for {model_type!r}")
        if not model["enabled"]:
            continue
        profile = manifest["model_profiles"][f"{provider}:{model['full_name']}"]
        name_en = localized_model_name(
            model, profile, presentation_variants, "en"
        )
        name_vi = localized_model_name(
            model, profile, presentation_variants, "vi"
        )
        name_ko = localized_model_name(
            model, profile, presentation_variants, "ko"
        )
        request_profile = manifest["vision_request_profiles"].get(
            f"{provider}:{model['full_name']}",
            {
                "input_order": "text-first",
                "media_resolution": "provider-default",
                "sampling": "provider-default",
                "max_output_tokens": manifest["constants"]["default_vision_max_output_tokens"],
                "structured_output": "unsupported",
                "restates_output": False,
            },
        )
        max_output_tokens = request_profile["max_output_tokens"]
        max_output_tokens_value = (
            "null" if max_output_tokens is None else str(max_output_tokens)
        )

        lines.extend(
            [
                "        PresetModelDescriptor(",
                f"            id = {kotlin_string(model['id'])},",
                f"            provider = PresetModelProvider.{PROVIDER_MAP[provider]},",
                f"            fullName = {kotlin_string(model['full_name'])},",
                f"            modelType = PresetModelType.{MODEL_TYPE_MAP[model_type]},",
                f"            displayName = {kotlin_string(name_en)},",
                f"            nameVi = {kotlin_string(name_vi)},",
                f"            nameKo = {kotlin_string(name_ko)},",
                f"            isNonLlm = {str(model['id'] in non_llm_ids).lower()},",
                f"            inputLanguageSet = {kotlin_string(profile.get('input_language_set', ''))},",
                f"            quotaEn = {kotlin_string(profile['quota_en'])},",
                f"            quotaVi = {kotlin_string(profile['quota_vi'])},",
                f"            quotaKo = {kotlin_string(profile['quota_ko'])},",
                f"            supportsSearchOverride = {str(profile['supports_search']).lower()},",
                f"            searchToolEnabledByDefault = {str(profile['search_tool_enabled_by_default']).lower()},",
                f"            reasoningPolicy = PresetReasoningPolicy.{REASONING_POLICY_MAP[profile['reasoning_policy']]},",
                f"            visionInputOrder = PresetVisionInputOrder.{VISION_INPUT_ORDER_MAP[request_profile['input_order']]},",
                f"            visionMediaResolution = PresetVisionMediaResolution.{VISION_MEDIA_RESOLUTION_MAP[request_profile['media_resolution']]},",
                f"            visionSamplingPolicy = PresetVisionSamplingPolicy.{VISION_SAMPLING_POLICY_MAP[request_profile['sampling']]},",
                f"            visionMaxOutputTokens = {max_output_tokens_value},",
                f"            visionMinimumDimension = {request_profile.get('minimum_dimension', 'null')},",
                f"            structuredOutputPolicy = PresetStructuredOutputPolicy.{STRUCTURED_OUTPUT_POLICY_MAP[request_profile['structured_output']]},",
                f"            restatesOutput = {str(request_profile.get('restates_output', False)).lower()},",
                f"            intelligenceTier = {profile['intelligence_tier']},",
                f"            typicalLatencyMs = {model['typical_latency_ms']},",
                f"            performanceSource = {kotlin_string(model['performance_source'])},",
                "        ),",
            ]
        )

    lines.extend(
        [
            "    )",
            "",
            "    val knownEndpoints: List<KnownPresetEndpoint> = listOf(",
        ]
    )
    for model in manifest["models"]:
        provider = model["provider"]
        if provider not in PROVIDER_MAP:
            continue
        lines.extend(
            [
                "        KnownPresetEndpoint(",
                f"            provider = PresetModelProvider.{PROVIDER_MAP[provider]},",
                f"            fullName = {kotlin_string(model['full_name'])},",
                f"            modelType = PresetModelType.{MODEL_TYPE_MAP[model['model_type']]},",
                f"            enabled = {str(model['enabled']).lower()},",
                "        ),",
            ]
        )
    lines.extend(
        [
            "    )",
            "",
            "    val endpointReasoningPolicies: Map<Pair<PresetModelProvider, String>, PresetReasoningPolicy> = mapOf(",
        ]
    )
    for profile_key, profile in manifest["model_profiles"].items():
        provider, full_name = profile_key.split(":", 1)
        if provider not in PROVIDER_MAP:
            continue
        policy = REASONING_POLICY_MAP[profile["reasoning_policy"]]
        lines.append(
            f"        (PresetModelProvider.{PROVIDER_MAP[provider]} to {kotlin_string(full_name)}) to PresetReasoningPolicy.{policy},"
        )
    lines.extend(
        [
            "    )",
            "",
            "    val withdrawnEndpoints: Set<String> = setOf(",
            *[
                f"        {kotlin_string(endpoint)},"
                for endpoint in manifest.get("withdrawn_models", {}).keys()
            ],
            "    )",
            "",
            "    val providerSettings = PresetProviderSettings(",
            f"        useGroq = {str(provider_defaults['use_groq']).lower()},",
            f"        useGemini = {str(provider_defaults['use_gemini']).lower()},",
            f"        useOpenRouter = {str(provider_defaults['use_openrouter']).lower()},",
            f"        useNvidia = {str(provider_defaults['use_nvidia']).lower()},",
            f"        useOllama = {str(provider_defaults['use_ollama']).lower()},",
            "    )",
            "",
            "    val modelPriorityChains = PresetModelPriorityChains(",
            "        imageToText = listOf(",
            *[f"            {kotlin_string(item)}," for item in priority_chains["image_to_text"]],
            "        ),",
            "        textToText = listOf(",
            *[f"            {kotlin_string(item)}," for item in priority_chains["text_to_text"]],
            "        ),",
            "    )",
            "",
            *[
                line
                for name, key in (
                    ("helpAssistant", "help_assistant"),
                    ("computerControlGrounding", "computer_control_grounding"),
                    ("controlThinking", "control_thinking"),
                    ("controlWorking", "control_working"),
                    ("controlStuck", "control_stuck"),
                    ("controlPainting", "control_painting"),
                    ("audioTranscription", "audio_transcription"),
                    ("audioInstruction", "audio_instruction"),
                )
                for line in (
                    f"    val {name}ModelChain: List<String> = listOf(",
                    *[f"        {kotlin_string(item)}," for item in feature_model_chains[key]],
                    "    )",
                    "",
                )
            ],
            "    val modelApiNamesById: Map<String, String> = models.associate { it.id to it.fullName }",
            "",
            "    fun apiModelName(modelId: String): String? = modelApiNamesById[modelId]",
            "}",
            "",
        ]
    )

    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text("\n".join(lines), encoding="utf-8")


def generate_preset_defaults_kotlin(manifest: dict, output_path: Path) -> None:
    constants = manifest["constants"]
    preset_defaults = manifest["preset_defaults"]

    lines: list[str] = [
        "package dev.screengoated.toolbox.mobile.shared.preset",
        "",
        "// Generated from catalog/model_catalog.json. Do not edit by hand.",
        f"const val DEFAULT_IMAGE_MODEL_ID = {kotlin_string(constants['default_image_model_id'])}",
        f"const val DEFAULT_TEXT_MODEL_ID = {kotlin_string(constants['default_text_model_id'])}",
        f"val DEFAULT_VISION_MAX_OUTPUT_TOKENS: Int? = {constants['default_vision_max_output_tokens'] if constants['default_vision_max_output_tokens'] is not None else 'null'}",
    ]

    for const_name, model_id in preset_defaults.items():
        lines.append(f"const val {const_name} = {kotlin_string(model_id)}")

    lines.append("")
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text("\n".join(lines), encoding="utf-8")


def generate_live_kotlin(manifest: dict, output_path: Path) -> None:
    constants = manifest["constants"]
    defaults = manifest["defaults"]
    aliases = manifest["realtime_transcription_aliases"]
    realtime_options = manifest["realtime_transcription_options"]
    engines = manifest["realtime_transcription_engines"]
    on_device_selectors = [
        selector
        for selector, engine in engines.items()
        if engine["on_device_engine"] is not None
    ]
    live_translation_providers = manifest["live_translation_providers"]
    tts_gemini_models = manifest["tts_gemini_models"]

    provider_api_by_id = {item["id"]: item["api_model"] for item in live_translation_providers}
    def realtime_option_label(option_id: str) -> str:
        return manifest["realtime_transcription_labels"][option_id]

    lines: list[str] = [
        "package dev.screengoated.toolbox.mobile.shared.live",
        "",
        "// Generated from catalog/model_catalog.json. Do not edit by hand.",
        "data class GeneratedGeminiLiveModelOption(",
        "    val apiModel: String,",
        "    val label: String,",
        ")",
        "",
        "data class GeneratedRealtimeTranscriptionOption(",
        "    val id: String,",
        "    val label: String,",
        ")",
        "",
        "/** Catalog-owned engine facts for one canonical realtime transcription selector. */",
        "data class GeneratedRealtimeTranscriptionEngine(",
        "    /** On-device engine family, or null for a cloud (network) selector. */",
        "    val onDeviceEngine: String?,",
        "    val platforms: Set<String>,",
        ")",
        "",
        "sealed interface GeneratedLiveThinkingConfig {",
        "    data class Budget(val value: Int) : GeneratedLiveThinkingConfig",
        "    data class Level(val value: String) : GeneratedLiveThinkingConfig",
        "}",
        "",
        "data class GeneratedLiveEndpointProfile(",
        "    val lifecycle: String,",
        "    val thinking: GeneratedLiveThinkingConfig?,",
        "    val maxOutputTokens: Long?,",
        "    val automaticActivityDetectionDefault: Boolean,",
        "    val protocol: String?,",
        "    val requireInteractionIdle: Boolean,",
        ")",
        "",
        "object GeneratedLiveModelCatalog {",
        f"    const val GEMINI_EMBEDDING_API_MODEL = {kotlin_string(constants['gemini_embedding_api_model'])}",
        "    val realtimeS2sModelIds: Set<String> = setOf(" + ", ".join(kotlin_string(item) for item in manifest["realtime_s2s_model_ids"]) + ")",
        f"    const val TRANSCRIPTION_GEMINI_2_5 = {kotlin_string(constants['gemini_live_audio_model_id_2_5'])}",
        f"    const val TRANSCRIPTION_GEMINI_3_1 = {kotlin_string(constants['gemini_live_audio_model_id_3_1'])}",
        f"    const val TRANSCRIPTION_GEMINI_S2S = {kotlin_string(constants['gemini_live_s2s_model_id'])}",
        f"    const val TRANSCRIPTION_GEMINI_TRANSLATE = {kotlin_string(constants['gemini_live_translate_model_id'])}",
        f"    const val TRANSCRIPTION_GEMINI_TRANSCRIBE = {kotlin_string(constants['gemini_transcribe_model_id'])}",
        f"    const val GEMINI_LIVE_API_MODEL_2_5 = {kotlin_string(constants['gemini_live_api_model_2_5'])}",
        f"    const val GEMINI_LIVE_API_MODEL_3_1 = {kotlin_string(constants['gemini_live_api_model_3_1'])}",
        f"    const val CONTROL_LIVE_API_MODEL = {kotlin_string(constants['control_live_api_model'])}",
        f"    const val PHONE_CONTROL_LIVE_API_MODEL = {kotlin_string(constants['phone_control_live_api_model'])}",
        f"    const val GEMINI_LIVE_TRANSLATE_API_MODEL = {kotlin_string(constants['gemini_live_translate_api_model'])}",
        f"    const val GEMINI_TRANSCRIBE_API_MODEL = {kotlin_string(constants['gemini_transcribe_api_model'])}",
        f"    const val GEMINI_TRANSCRIBE_BATCH_API_MODEL = {kotlin_string(constants['gemini_transcribe_batch_api_model'])}",
        f"    const val DEFAULT_TTS_GEMINI_MODEL = {kotlin_string(defaults['tts_gemini_live_model'])}",
        f"    const val DEFAULT_TRANSCRIPTION_PROVIDER_ID = {kotlin_string(defaults['live_session_transcription_provider_id'])}",
        f"    const val DEFAULT_TRANSLATION_PROVIDER_ID = {kotlin_string(defaults['live_session_translation_provider_id'])}",
        f"    const val TRANSLATION_PROVIDER_LLM = {kotlin_string(constants['realtime_translation_model_llm'])}",
        f"    const val TRANSLATION_PROVIDER_GTX = {kotlin_string(constants['realtime_translation_model_gtx'])}",
        f"    const val GTX_API_MODEL = {kotlin_string(provider_api_by_id[constants['realtime_translation_model_gtx']])}",
        "",
        "    val ttsGeminiModels: List<GeneratedGeminiLiveModelOption> = listOf(",
    ]

    for option in tts_gemini_models:
        lines.extend(
            [
                "        GeneratedGeminiLiveModelOption(",
                f"            apiModel = {kotlin_string(option['api_model'])},",
                f"            label = {kotlin_string(option['label'])},",
                "        ),",
            ]
        )

    lines.extend([
        "    )",
        "",
        "    fun endpointProfile(apiModel: String): GeneratedLiveEndpointProfile? = when (apiModel) {",
    ])
    for endpoint, metadata in manifest["endpoints"].items():
        thinking = metadata.get("live_thinking")
        if thinking is None:
            thinking_value = "null"
        else:
            constructor = "Budget" if thinking["kind"] == "budget" else "Level"
            value = str(thinking["value"]) if thinking["kind"] == "budget" else kotlin_string(thinking["value"])
            thinking_value = f"GeneratedLiveThinkingConfig.{constructor}({value})"
        limit = metadata.get("live_max_output_tokens")
        limit_value = "null" if limit is None else f"{limit}L"
        activity_detection = str(
            metadata.get("live_automatic_activity_detection_default", False)
        ).lower()
        protocol = metadata.get("live_protocol")
        protocol_value = "null" if protocol is None else kotlin_string(protocol)
        interaction_idle = str(metadata.get("live_completion") == "interaction-idle").lower()
        lines.append(
            f"        {kotlin_string(endpoint)} -> GeneratedLiveEndpointProfile("
            f"lifecycle = {kotlin_string(metadata['lifecycle'])}, thinking = {thinking_value}, "
            f"maxOutputTokens = {limit_value}, automaticActivityDetectionDefault = {activity_detection}, "
            f"protocol = {protocol_value}, requireInteractionIdle = {interaction_idle})"
        )
    lines.extend(["        else -> null", "    }", ""])

    lines.extend([
        "    fun thinkingConfig(apiModel: String): GeneratedLiveThinkingConfig? =",
        "        endpointProfile(apiModel)?.thinking",
        "",
        "    fun maxOutputTokens(apiModel: String): Long? =",
        "        endpointProfile(apiModel)?.maxOutputTokens",
        "",
    ])

    lines.extend(
        [
            "    val realtimeTranscriptionOptions: List<GeneratedRealtimeTranscriptionOption> = listOf(",
        ]
    )

    for option_id in realtime_options["android"]:
        lines.extend(
            [
                "        GeneratedRealtimeTranscriptionOption(",
                f"            id = {kotlin_string(option_id)},",
                f"            label = {kotlin_string(realtime_option_label(option_id))},",
                "        ),",
            ]
        )

    lines.extend(
        [
            "    )",
            "",
            "    fun realtimeTranscriptionEngine(canonicalId: String): GeneratedRealtimeTranscriptionEngine? =",
            "        when (canonicalId) {",
        ]
    )
    for selector, engine in engines.items():
        on_device = engine["on_device_engine"]
        platforms = ", ".join(kotlin_string(item) for item in engine["platforms"])
        lines.append(
            f"            {kotlin_string(selector)} -> GeneratedRealtimeTranscriptionEngine("
            f"onDeviceEngine = {'null' if on_device is None else kotlin_string(on_device)}, "
            f"platforms = setOf({platforms}))"
        )
    lines.extend(
        [
            "            else -> null",
            "        }",
            "",
            "    fun normalizeTranscriptionModelId(modelId: String): String {",
            "        return when (modelId) {",
        ]
    )

    for alias, normalized in aliases.items():
        lines.append(f"            {kotlin_string(alias)} -> {kotlin_string(normalized)}")

    lines.extend(
        [
            f"            else -> {kotlin_string(defaults['live_session_transcription_provider_id'])}",
            "        }",
            "    }",
            "",
            "    fun defaultTranscriptionProvider(modelId: String = DEFAULT_TRANSCRIPTION_PROVIDER_ID): ProviderDescriptor {",
            "        return when (normalizeTranscriptionModelId(modelId)) {",
        ]
    )
    # On-device selectors carry no API model; the canonical selector is the model.
    for selector in on_device_selectors:
        lines.append(
            f"            {kotlin_string(selector)} -> ProviderDescriptor("
            f"id = {kotlin_string(selector)}, model = {kotlin_string(selector)})"
        )
    for model in manifest["models"]:
        if model["provider"] == "gemini-live" and model["model_type"] == "Audio" and model["enabled"]:
            lines.extend([
                f"            {kotlin_string(model['id'])} -> ProviderDescriptor(",
                f"                id = {kotlin_string(model['id'])},",
                f"                model = {kotlin_string(model['full_name'])},",
                "            )",
            ])
    lines.extend(
        [
            "            else -> ProviderDescriptor(",
            "                id = TRANSCRIPTION_GEMINI_2_5,",
            "                model = GEMINI_LIVE_API_MODEL_2_5,",
            "            )",
            "        }",
            "    }",
            "",
            "    fun normalizeTtsGeminiModel(apiModel: String): String {",
            "        return ttsGeminiModels",
            "            .firstOrNull { it.apiModel == apiModel }",
            "            ?.apiModel",
            "            ?: DEFAULT_TTS_GEMINI_MODEL",
            "    }",
            "",
            "    fun translationProviderDescriptor(id: String = DEFAULT_TRANSLATION_PROVIDER_ID): ProviderDescriptor {",
            "        return when (id) {",
            "            TRANSLATION_PROVIDER_GTX -> ProviderDescriptor(",
            "                id = TRANSLATION_PROVIDER_GTX,",
            "                model = GTX_API_MODEL,",
            "            )",
            "",
            "            else -> ProviderDescriptor(",
            "                id = TRANSLATION_PROVIDER_LLM,",
            '                model = "",',
            "            )",
            "        }",
            "    }",
            "}",
            "",
        ]
    )

    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text("\n".join(lines), encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--manifest-source", required=True)
    parser.add_argument("--preset-output")
    parser.add_argument("--preset-defaults-output")
    parser.add_argument("--live-output")
    parser.add_argument("--validate-only", action="store_true")
    args = parser.parse_args()

    if not args.validate_only and not args.preset_output and not args.preset_defaults_output and not args.live_output:
        raise SystemExit("At least one output must be provided.")

    manifest = load_manifest(Path(args.manifest_source))

    if args.preset_output:
        generate_preset_kotlin(manifest, Path(args.preset_output))
        languages = json.loads(Path(args.manifest_source).with_name("whisper-languages.json").read_text(encoding="utf-8"))
        speech_lines = [
            "package dev.screengoated.toolbox.mobile.preset",
            "",
            "// Generated from catalog/whisper-languages.json. Do not edit by hand.",
            "internal val whisperSpeechLanguages: List<Pair<String, String>> = listOf(",
        ]
        speech_lines.extend(f"    {kotlin_string(row['value'])} to {kotlin_string(row['label'])}," for row in languages)
        speech_lines.extend([
            ")",
            "",
            "internal fun whisperLanguageCode(value: String?): String? =",
            "    whisperSpeechLanguages.firstOrNull { it.first.equals(value?.trim(), ignoreCase = true) }?.first",
            "",
        ])
        Path(args.preset_output).with_name("GeneratedSpeechLanguages.kt").write_text("\n".join(speech_lines), encoding="utf-8")
    if args.preset_defaults_output:
        generate_preset_defaults_kotlin(manifest, Path(args.preset_defaults_output))
        presets = preset_catalog.load(Path(args.manifest_source).with_name("presets.json"))
        Path(args.preset_defaults_output).with_name("GeneratedDefaultPresets.kt").write_text(
            preset_catalog.kotlin(presets, android_model_ids(manifest), kotlin_string),
            encoding="utf-8",
        )
    if args.live_output:
        generate_live_kotlin(manifest, Path(args.live_output))


if __name__ == "__main__":
    main()
