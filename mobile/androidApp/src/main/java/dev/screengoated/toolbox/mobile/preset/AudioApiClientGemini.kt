package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.live.GeneratedLiveModelCatalog
import dev.screengoated.toolbox.mobile.shared.live.TranscriptionDelivery
import dev.screengoated.toolbox.mobile.SgtMobileApplication
import dev.screengoated.toolbox.mobile.service.GeminiTranscribeVocabulary
import dev.screengoated.toolbox.mobile.service.LiveSetupFailure
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import kotlin.coroutines.coroutineContext

internal suspend fun AudioApiClient.transcribeWithGemini(
    model: PresetModelDescriptor,
    prompt: String,
    wavBytes: ByteArray,
    apiKey: String,
    onChunk: (String) -> Unit,
    streamingEnabled: Boolean,
): String {
    if (apiKey.isBlank()) throw IOException("NO_API_KEY:google")
    if (model.fullName.contains("gemma-4-")) {
        throw IOException("Unsupported audio model: ${model.fullName}")
    }
    val payload = buildGeminiAudioPayload(
        model = model,
        prompt = prompt,
        wavBytes = wavBytes,
        vocabulary = transcriptionVocabulary(),
    )
    val dedicatedTranscribe = model.fullName == GeneratedLiveModelCatalog.GEMINI_TRANSCRIBE_BATCH_API_MODEL
    val useStreaming = streamingEnabled && !dedicatedTranscribe
    val action = if (useStreaming) "streamGenerateContent?alt=sse" else "generateContent"
    val request = Request.Builder()
        .url("$GEMINI_ENDPOINT/${model.fullName}:$action")
        .header("x-goog-api-key", apiKey)
        .header("Content-Type", "application/json")
        .post(payload.toString().toRequestBody(jsonMediaType))
        .build()

    val policy = audioRequestDeadlinePolicy(model, wavBytes.size)
    return if (useStreaming) {
        val requestContext = coroutineContext
        val call = httpClient.newPresetCall(request, model, streamingEnabled = true, requestContext[Job], policy = policy)
        call.execute().use { response ->
            ModelUsageStats.update(model.provider, model.fullName, response.headers)
            if (!response.isSuccessful) {
                val code = response.code
                if (code == 401) throw IOException(invalidApiKeyMessage("google"))
                throw IOException(response.providerFailureMessage("Gemini audio request"))
            }
            val body = response.body
            body.charStream().buffered().useLines { lines ->
                consumeGeminiStream(lines.onEach { requestContext.ensureActive() }) { delta ->
                    requestContext.ensureActive()
                    if (delta.content.isNotEmpty()) onChunk(delta.content)
                }
            }
        }
    } else {
        httpClient.newPresetCall(request, model, streamingEnabled = false, policy = policy).execute().use { response ->
            ModelUsageStats.update(model.provider, model.fullName, response.headers)
            if (!response.isSuccessful) {
                val code = response.code
                if (code == 401) throw IOException(invalidApiKeyMessage("google"))
                throw IOException(response.providerFailureMessage("Gemini audio request"))
            }
            val body = response.body.string().orEmpty()
            parseGeminiCompletion(JSONObject(body))
        }
    }
}

/** Transcribes a finished recording with a Live row. */
internal suspend fun AudioApiClient.transcribeWithGeminiLiveInput(
    model: PresetModelDescriptor,
    wavBytes: ByteArray,
    apiKey: String,
    onChunk: (String) -> Unit,
): String {
    // The dedicated endpoint listens to live speech; its batch sibling takes files.
    if (isDedicatedLiveTranscribe(model.fullName)) {
        return transcribeWithGemini(
            model = model.copy(
                provider = PresetModelProvider.GOOGLE,
                fullName = GeneratedLiveModelCatalog.GEMINI_TRANSCRIBE_BATCH_API_MODEL,
            ),
            prompt = "",
            wavBytes = wavBytes,
            apiKey = apiKey,
            onChunk = onChunk,
            streamingEnabled = false,
        )
    }
    return transcribeRecordingWithGeminiLive(
        httpClient = httpClient,
        model = model.fullName,
        apiKey = apiKey,
        samples = PresetAudioCodec.decodePcm16MonoWav(wavBytes),
        onChunk = onChunk,
    )
}

/**
 * Opens preset streaming dictation: the first session must open (its failure
 * is thrown), after which a dropped session is replaced without losing audio
 * or committed text. [onStreamFailed] receives what ended the stream early.
 */
internal suspend fun AudioApiClient.openGeminiLiveDictation(
    model: PresetModelDescriptor,
    apiKey: String,
    onChunk: (String) -> Unit,
    onInterim: (String) -> Unit,
    onStreamFailed: (Throwable) -> Unit,
): AudioStreamingSession {
    if (apiKey.isBlank()) throw IOException("NO_API_KEY:google")
    val dedicated = isDedicatedLiveTranscribe(model.fullName)
    val vocabulary = transcriptionVocabulary()
    val open: DictationOpener = { handle, stopped ->
        GeminiLiveDictationSocket.open(
            httpClient,
            apiKey,
            geminiLiveInputSetup(model.fullName, manualActivity = false, vocabulary, handle),
            stopped,
        )
    }
    val first = try {
        requireNotNull(open(null) { false })
    } catch (refused: LiveSetupFailure) {
        throw refused.cause ?: refused
    }
    val transcript = GeminiLiveInputTranscript(dedicated, TranscriptionDelivery(), StringBuilder(), StringBuilder(), onInterim, onChunk)
    val stream = GeminiLiveDictationStream(
        dedicated, transcript, first, open, android.os.SystemClock::elapsedRealtime, liveClosingSilence(model.fullName),
    )
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    var failure: Throwable? = null
    val loop = scope.launch { failure = stream.run()?.also(onStreamFailed) }
    return object : AudioStreamingSession {
        override suspend fun appendPcm16Chunk(chunk: ShortArray) = stream.append(chunk)

        override suspend fun finish(): AudioStreamingTranscriptResult {
            stream.stop()
            loop.join()
            return AudioStreamingTranscriptResult(transcript = stream.finish(), endedEarly = failure != null)
        }

        override fun cancel() {
            stream.cancel()
            scope.cancel()
        }
    }
}

private fun buildGeminiAudioPayload(
    model: PresetModelDescriptor,
    prompt: String,
    wavBytes: ByteArray,
    vocabulary: List<String>,
): JSONObject {
    val audio = AudioUpload.fromWav(wavBytes)
    val contentParts = JSONArray()
    if (prompt.isNotBlank() && model.fullName != GeneratedLiveModelCatalog.GEMINI_TRANSCRIBE_BATCH_API_MODEL) {
        contentParts.put(JSONObject().put("text", prompt))
    }
    contentParts.put(
        JSONObject().put(
            "inline_data",
            JSONObject()
                .put("mime_type", audio.mediaType)
                .put("data", java.util.Base64.getEncoder().encodeToString(audio.bytes)),
        ),
    )
    val payload = JSONObject().put(
        "contents",
        JSONArray().put(
            JSONObject()
                .put("role", "user")
                .put("parts", contentParts),
        ),
    )

    if (model.fullName == GeneratedLiveModelCatalog.GEMINI_TRANSCRIBE_BATCH_API_MODEL) {
        payload.put(
            "generationConfig",
            JSONObject().put(
                "audioTranscriptionConfig",
                JSONObject()
                    .put("languageCodes", JSONArray())
                    .put("mode", "SMART")
                    .put("customVocabulary", JSONArray(vocabulary)),
            ),
        )
    } else PresetModelCatalog.geminiThinkingConfig(model.provider, model.fullName)?.let { thinking ->
        val thinkingConfig = JSONObject().apply {
            thinking.forEach { (key, value) ->
                when (value) {
                    is Boolean -> put(key, value)
                    is Number -> put(key, value)
                    else -> put(key, value.toString())
                }
            }
        }
        payload.put(
            "generationConfig",
            JSONObject().put("thinkingConfig", thinkingConfig),
        )
    }

    return payload
}

private fun AudioApiClient.transcriptionVocabulary(): List<String> {
    val stored = runCatching {
        (appContext.applicationContext as SgtMobileApplication)
            .appContainer
            .repository
            .currentConfig()
            .customVocabulary
    }.getOrNull()
    return if (stored != null) {
        GeminiTranscribeVocabulary.replace(stored).entries
    } else {
        GeminiTranscribeVocabulary.snapshot().entries
    }
}
