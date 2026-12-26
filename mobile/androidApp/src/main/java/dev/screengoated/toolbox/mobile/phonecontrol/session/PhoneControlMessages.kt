package dev.screengoated.toolbox.mobile.phonecontrol.session

import android.content.Context
import android.graphics.Bitmap
import dev.screengoated.toolbox.mobile.phonecontrol.GeneratedPhoneControlContract
import dev.screengoated.toolbox.mobile.phonecontrol.tools.PhoneControlToolRegistry
import dev.screengoated.toolbox.mobile.shared.live.GeneratedLiveModelCatalog
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import java.io.ByteArrayOutputStream
import java.util.Base64
import kotlin.math.min
import kotlin.math.sqrt

internal data class PhoneControlContractAssets(
    val functionDeclarations: JsonArray,
    val canonicalPrompt: String,
    val actionCoreTools: JsonArray = JsonArray(emptyList()),
) {
    companion object {
        fun load(context: Context, json: Json): PhoneControlContractAssets {
            val catalog = context.assets.open(GeneratedPhoneControlContract.CATALOG_ASSET_PATH)
                .bufferedReader()
                .use { json.parseToJsonElement(it.readText()) as JsonObject }
            val declarations = catalog["functionDeclarations"] as? JsonArray
                ?: error("Phone Control catalog has no functionDeclarations array")
            check(declarations.size == GeneratedPhoneControlContract.STATIC_DECLARATION_COUNT) {
                "Phone Control catalog declaration count mismatch"
            }
            validatedLiveDeclarations(declarations)
            val actionCore = (catalog["actionCoreTools"] as? JsonArray) ?: JsonArray(emptyList())
            val prompt = context.assets.open(GeneratedPhoneControlContract.PROMPT_CORE_ASSET_PATH)
                .bufferedReader()
                .use { it.readText() }
            check(GeneratedPhoneControlContract.PLATFORM_DEVICE_TOKEN in prompt) {
                "Canonical Phone Control prompt lost platform token"
            }
            return PhoneControlContractAssets(declarations, prompt, actionCore)
        }
    }
}

internal fun validatedLiveDeclarations(declarations: JsonArray): Map<String, JsonObject> {
    val selected = declarations.map { value ->
        val declaration = value as? JsonObject ?: error("Tool declaration is not an object")
        val name = (declaration["name"] as? JsonPrimitive)?.contentOrNull?.takeIf(String::isNotBlank)
            ?: error("Tool declaration has no name")
        check(declaration["parameters"] is JsonObject) { "Tool declaration has no parameter schema" }
        name to declaration
    }
    check(selected.map { it.first }.toSet().size == selected.size) { "Tool declaration names are duplicated" }
    check(selected.map { it.first }.toSet() == GeneratedPhoneControlContract.LIVE_TOOLS) {
        "Live declarations do not match the canonical Dual-Core contract"
    }
    return selected.toMap()
}

internal fun validatedPhoneControlDeclarations(declarations: JsonArray): Map<String, JsonObject> {
    val selected = declarations.map { value ->
        val declaration = value as? JsonObject ?: error("Tool declaration is not an object")
        val name = (declaration["name"] as? JsonPrimitive)?.contentOrNull?.takeIf(String::isNotBlank)
            ?: error("Tool declaration has no name")
        check(declaration["parameters"] is JsonObject) { "Tool declaration has no parameter schema" }
        name to declaration
    }
    check(selected.map { it.first }.toSet().size == selected.size) { "Tool declaration names are duplicated" }
    check(selected.map { it.first }.toSet() == PhoneControlToolRegistry.byName.keys) {
        "Session declarations do not match the executable tool registry"
    }
    return selected.toMap()
}

internal fun buildPhoneControlSetupPayload(
    assets: PhoneControlContractAssets,
    capabilityContext: String,
    voiceName: String,
    resumptionHandle: String? = null,
): String {
    val instruction = buildString {
        append(
            assets.canonicalPrompt.replace(
                GeneratedPhoneControlContract.PLATFORM_DEVICE_TOKEN,
                "Android device",
            ),
        )
        append('\n')
        append(CONTROLLER_RULES)
        append('\n')
        append(SESSION_RULES)
        if (capabilityContext.isNotBlank()) {
            append('\n')
            append(capabilityContext)
        }
    }
    val blockingDeclarations = buildJsonArray {
        assets.functionDeclarations.forEach { element ->
            val obj = element as? JsonObject ?: return@forEach
            add(
                buildJsonObject {
                    obj.forEach { (k, v) -> put(k, v) }
                    put("behavior", "BLOCKING")
                },
            )
        }
    }
    val tools = buildJsonArray {
        add(buildJsonObject { put("functionDeclarations", blockingDeclarations) })
    }
    val model = GeneratedLiveModelCatalog.PHONE_CONTROL_LIVE_API_MODEL
    val modelPath = if (model.startsWith("models/")) model else "models/$model"
    return buildJsonObject {
        put(
            "setup",
            buildJsonObject {
                put("model", modelPath)
                put(
                    "generationConfig",
                    buildJsonObject {
                        put(
                            "responseModalities",
                            buildJsonArray { add(JsonPrimitive("AUDIO")) },
                        )
                        put(
                            "thinkingConfig",
                            buildJsonObject { put("thinkingLevel", "MINIMAL") },
                        )
                        put(
                            "speechConfig",
                            buildJsonObject {
                                put(
                                    "voiceConfig",
                                    buildJsonObject {
                                        put(
                                            "prebuiltVoiceConfig",
                                            buildJsonObject {
                                                put("voiceName", voiceName.ifBlank { "Aoede" })
                                            },
                                        )
                                    },
                                )
                            },
                        )
                    },
                )
                put(
                    "systemInstruction",
                    buildJsonObject {
                        put(
                            "parts",
                            buildJsonArray {
                                add(buildJsonObject { put("text", instruction) })
                            },
                        )
                    },
                )
                put("inputAudioTranscription", JsonObject(emptyMap()))
                put("outputAudioTranscription", JsonObject(emptyMap()))
                put("tools", tools)
                put(
                    "sessionResumption",
                    buildJsonObject {
                        resumptionHandle
                            ?.takeIf(String::isNotBlank)
                            ?.let { put("handle", it) }
                    },
                )
                put(
                    "contextWindowCompression",
                    buildJsonObject {
                        put("triggerTokens", "40000")
                        put(
                            "slidingWindow",
                            buildJsonObject { put("targetTokens", "16000") },
                        )
                    },
                )
                put(
                    "realtimeInputConfig",
                    buildJsonObject {
                        put(
                            "automaticActivityDetection",
                            buildJsonObject {
                                put("startOfSpeechSensitivity", "START_SENSITIVITY_HIGH")
                                put("endOfSpeechSensitivity", "END_SENSITIVITY_HIGH")
                                put("prefixPaddingMs", 300)
                                put("silenceDurationMs", 300)
                            },
                        )
                        put("activityHandling", "START_OF_ACTIVITY_INTERRUPTS")
                    },
                )
            },
        )
    }.toString()
}

internal fun buildPhoneControlAudioPayload(samples: ShortArray): String {
    val bytes = ByteArray(samples.size * 2)
    samples.forEachIndexed { index, sample ->
        bytes[index * 2] = (sample.toInt() and 0xFF).toByte()
        bytes[index * 2 + 1] = ((sample.toInt() ushr 8) and 0xFF).toByte()
    }
    return buildJsonObject {
        put(
            "realtimeInput",
            buildJsonObject {
                put(
                    "audio",
                    buildJsonObject {
                        put("data", Base64.getEncoder().encodeToString(bytes))
                        put("mimeType", "audio/pcm;rate=16000")
                    },
                )
            },
        )
    }.toString()
}

internal fun buildPhoneControlScreenPayload(bitmap: Bitmap): String {
    return buildPhoneControlScreenPayload(encodePhoneControlScreenImage(bitmap))
}

internal fun encodePhoneControlScreenImage(bitmap: Bitmap): ByteArray {
    var ownedBitmap: Bitmap? = null
    var candidate = bitmap
    try {
        val scale = boundedBitmapScale(bitmap.width, bitmap.height)
        if (scale < 1f) {
            candidate = Bitmap.createScaledBitmap(
                bitmap,
                (bitmap.width * scale).toInt().coerceAtLeast(1),
                (bitmap.height * scale).toInt().coerceAtLeast(1),
                true,
            )
            ownedBitmap = candidate
        }
        return encodeBoundedJpeg(candidate)
    } finally {
        ownedBitmap?.recycle()
    }
}

internal fun buildPhoneControlScreenPayload(encodedJpeg: ByteArray): String = buildJsonObject {
    put(
        "realtimeInput",
        buildJsonObject {
            put(
                "video",
                buildJsonObject {
                    put("data", Base64.getEncoder().encodeToString(encodedJpeg))
                    put("mimeType", "image/jpeg")
                },
            )
        },
    )
}.toString()

internal fun buildPhoneControlTextPayload(text: String): String = buildJsonObject {
    put("realtimeInput", buildJsonObject { put("text", text) })
}.toString()

internal fun buildPhoneControlToolResponse(
    id: String,
    name: String,
    response: JsonObject,
): String = buildJsonObject {
    put(
        "toolResponse",
        buildJsonObject {
            put(
                "functionResponses",
                buildJsonArray {
                    add(
                        buildJsonObject {
                            put("id", id)
                            put("name", name)
                            put("response", response)
                        },
                    )
                },
            )
        },
    )
}.toString()

private fun boundedBitmapScale(width: Int, height: Int): Float {
    require(width > 0 && height > 0) { "Screen frame dimensions must be positive" }
    val dimensionScale = MAX_SCREEN_DIMENSION.toFloat() / maxOf(width, height)
    val pixelScale = sqrt(MAX_SCREEN_PIXELS.toDouble() / (width.toDouble() * height)).toFloat()
    return min(1f, min(dimensionScale, pixelScale))
}

private fun encodeBoundedJpeg(bitmap: Bitmap): ByteArray {
    val output = ByteArrayOutputStream()
    var quality = SCREEN_JPEG_QUALITY
    while (quality >= MIN_SCREEN_JPEG_QUALITY) {
        output.reset()
        check(bitmap.compress(Bitmap.CompressFormat.JPEG, quality, output)) {
            "Could not encode Phone Control screen frame"
        }
        if (output.size() <= MAX_SCREEN_JPEG_BYTES) return output.toByteArray()
        quality -= SCREEN_JPEG_QUALITY_STEP
    }
    error("Phone Control screen frame exceeded the encoded-size limit")
}

private const val MAX_SCREEN_DIMENSION = 1_280
private const val MAX_SCREEN_PIXELS = 1_200_000
private const val MAX_SCREEN_JPEG_BYTES = 640 * 1_024
private const val SCREEN_JPEG_QUALITY = 82
private const val MIN_SCREEN_JPEG_QUALITY = 42
private const val SCREEN_JPEG_QUALITY_STEP = 10
private const val CONTROLLER_RULES =
    "ROUTING: Live is audio-only and sees no screen images. Delegate every device inspection, " +
        "action, read, search, media control, or command request to the Action Core via act. " +
        "Report only facts returned by Action Core."
private const val SESSION_RULES =
    "Interpret communicative intent, not grammatical form. Proceed directly without " +
        "confirmation prompts; instant local stop ends work at any moment."
