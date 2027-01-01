package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveMediaResolution
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSetupSpec
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveTranscriptionMode
import dev.screengoated.toolbox.mobile.shared.live.GeneratedLiveModelCatalog
import dev.screengoated.toolbox.mobile.shared.live.buildGeminiLiveSetup
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** Whether [modelName] speaks the dedicated SMART live-transcribe protocol. */
internal fun isDedicatedLiveTranscribe(modelName: String): Boolean =
    GeneratedLiveModelCatalog.endpointProfile(modelName)?.protocol == "live-transcribe"

/**
 * 16 kHz samples of silence that must follow the last sound. A translation
 * endpoint writes and speaks a few seconds behind what it hears, and only
 * further sound brings out its last words.
 */
internal fun liveClosingSilence(modelName: String): ShortArray {
    val trails = GeneratedLiveModelCatalog.endpointProfile(modelName)?.protocol == "live-translate"
    return ShortArray(if (trails) 5 * 16_000 else 0)
}

/**
 * The setup message of a preset Gemini Live input session. A dedicated
 * transcription session asks for resumption and, when reopening, carries
 * [resumptionHandle] so the provider can continue its document.
 */
internal fun geminiLiveInputSetup(
    modelName: String,
    manualActivity: Boolean,
    vocabulary: List<String>,
    resumptionHandle: String? = null,
): String {
    val dedicated = isDedicatedLiveTranscribe(modelName)
    val endpoint = GeneratedLiveModelCatalog.endpointProfile(modelName)
    val extensions = when {
        dedicated -> buildJsonObject {
            put("sessionResumption", buildJsonObject { resumptionHandle?.let { put("handle", it) } })
        }
        manualActivity -> buildJsonObject {
            put("realtimeInputConfig", buildJsonObject {
                put("automaticActivityDetection", buildJsonObject { put("disabled", true) })
            })
        }
        endpoint?.automaticActivityDetectionDefault == true -> buildJsonObject {
            put("realtimeInputConfig", buildJsonObject {
                put("automaticActivityDetection", buildJsonObject {
                    put("startOfSpeechSensitivity", "START_SENSITIVITY_HIGH")
                    put("endOfSpeechSensitivity", "END_SENSITIVITY_HIGH")
                    put("prefixPaddingMs", 80)
                    put("silenceDurationMs", 320)
                })
                put("turnCoverage", "TURN_INCLUDES_ONLY_ACTIVITY")
            })
        }
        else -> JsonObject(emptyMap())
    }
    return buildGeminiLiveSetup(
        GeminiLiveSetupSpec(
            apiModel = modelName,
            responseModalities = if (dedicated) listOf("TEXT") else listOf("AUDIO"),
            mediaResolution = GeminiLiveMediaResolution.LOW,
            transcriptionMode = GeminiLiveTranscriptionMode.INPUT,
            inputAudioTranscriptionConfig = if (dedicated) {
                buildJsonObject {
                    put("languageCodes", buildJsonArray {})
                    put("mode", "SMART")
                    put("customVocabulary", buildJsonArray { vocabulary.forEach { add(JsonPrimitive(it)) } })
                }
            } else {
                buildJsonObject {}
            },
            setupExtensions = extensions,
        ),
    ).toString()
}
