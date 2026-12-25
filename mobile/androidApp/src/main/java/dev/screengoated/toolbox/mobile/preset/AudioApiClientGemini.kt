package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionException
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionFailure
import dev.screengoated.toolbox.mobile.shared.live.GeneratedLiveModelCatalog
import dev.screengoated.toolbox.mobile.shared.live.TranscriptionDelivery
import dev.screengoated.toolbox.mobile.shared.live.geminiLiveWebSocketRequest
import dev.screengoated.toolbox.mobile.shared.live.parseGeminiLiveServerFrame
import dev.screengoated.toolbox.mobile.SgtMobileApplication
import dev.screengoated.toolbox.mobile.service.GeminiTranscribeVocabulary
import dev.screengoated.toolbox.mobile.service.LiveSetupFailure
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.util.concurrent.LinkedBlockingDeque
import java.util.concurrent.atomic.AtomicBoolean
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

internal suspend fun AudioApiClient.transcribeWithGeminiLiveInput(
    model: PresetModelDescriptor,
    wavBytes: ByteArray,
    apiKey: String,
    onChunk: (String) -> Unit,
): String {
    val session = openGeminiLiveInputSession(
        model = model,
        apiKey = apiKey,
        onChunk = onChunk,
        manualActivity = GeneratedLiveModelCatalog.endpointProfile(model.fullName)?.protocol == "native-audio",
    )
    val samples = PresetAudioCodec.decodePcm16MonoWav(wavBytes)
    try {
        val chunkSize = 1_600
        var offset = 0
        while (offset < samples.size) {
            coroutineContext.ensureActive()
            val end = (offset + chunkSize).coerceAtMost(samples.size)
            session.appendPcm16Chunk(samples.copyOfRange(offset, end))
            offset = end
            kotlinx.coroutines.delay(10)
        }
        return session.finish().transcript
    } finally {
        session.cancel()
    }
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
    val stream = GeminiLiveDictationStream(dedicated, transcript, first, open, android.os.SystemClock::elapsedRealtime)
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

private suspend fun AudioApiClient.openGeminiLiveInputSession(
    model: PresetModelDescriptor,
    apiKey: String,
    onChunk: (String) -> Unit,
    manualActivity: Boolean,
): AudioStreamingSession {
    if (apiKey.isBlank()) throw IOException("NO_API_KEY:google")
    val events = LinkedBlockingDeque<GeminiLiveInputEvent>()
    val setupReady = kotlinx.coroutines.CompletableDeferred<Unit>()
    val transcript = StringBuilder()
    val finalTranscript = StringBuilder()
    val delivery = TranscriptionDelivery()
    val closed = AtomicBoolean(false)
    val dedicatedTranscribe = isDedicatedLiveTranscribe(model.fullName)
    val inputBoundary = GeminiLiveInputTurnBoundary(dedicatedTranscribe, android.os.SystemClock::elapsedRealtime)
    val setupPayload = geminiLiveInputSetup(model.fullName, manualActivity, transcriptionVocabulary())
    val socket = httpClient.newWebSocket(
        geminiLiveWebSocketRequest(apiKey),
        object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                webSocket.send(setupPayload)
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                if (closed.get()) return
                handleGeminiLiveMessage(
                    message = text,
                    setupReady = setupReady,
                    events = events,
                    transcript = transcript,
                    finalTranscript = finalTranscript,
                    onChunk = onChunk,
                    dedicatedTranscribe = dedicatedTranscribe,
                    delivery = delivery,
                )
            }

            override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                if (closed.get()) return
                handleGeminiLiveMessage(
                    message = bytes.utf8(),
                    setupReady = setupReady,
                    events = events,
                    transcript = transcript,
                    finalTranscript = finalTranscript,
                    onChunk = onChunk,
                    dedicatedTranscribe = dedicatedTranscribe,
                    delivery = delivery,
                )
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                if (!setupReady.isCompleted) {
                    setupReady.completeExceptionally(t)
                }
                events.offer(GeminiLiveInputEvent.Error(t.message ?: "Gemini Live websocket failed."))
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                failPendingSetup(setupReady, GeminiLiveClosed.of(code, reason))
                events.offer(GeminiLiveInputEvent.Closed)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                failPendingSetup(setupReady, GeminiLiveClosed.of(code, reason))
                events.offer(GeminiLiveInputEvent.Closed)
            }
        },
    )
    try {
        kotlinx.coroutines.withTimeout(20_000) { setupReady.await() }
    } catch (error: Throwable) {
        inputBoundary.cancel()
        closeSocketIfNeeded(socket, closed)
        throw error
    }
    if (manualActivity && !socket.send("{\"realtimeInput\":{\"activityStart\":{}}}")) {
        closeSocketIfNeeded(socket, closed)
        throw IOException("Gemini Live activity start failed")
    }
    val sendEnd = {
        socket.send(if (manualActivity) "{\"realtimeInput\":{\"activityEnd\":{}}}" else "{\"realtimeInput\":{\"audioStreamEnd\":true}}")
    }
    val boundaryScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    if (dedicatedTranscribe) boundaryScope.launch {
        while (isActive && !closed.get()) {
            delay(50)
            try {
                inputBoundary.poll(sendEnd)
            } catch (error: IOException) {
                events.offer(GeminiLiveInputEvent.Error(error.message.orEmpty()))
                return@launch
            }
        }
    }
    return object : AudioStreamingSession {
        override suspend fun appendPcm16Chunk(chunk: ShortArray) {
            coroutineContext.ensureActive()
            val payload = JSONObject()
                .put(
                    "realtimeInput",
                    JSONObject().put(
                        "audio",
                        JSONObject()
                            .put("mimeType", "audio/pcm;rate=16000")
                            .put(
                                "data",
                                android.util.Base64.encodeToString(shortArrayToLittleEndianBytes(chunk), android.util.Base64.NO_WRAP),
                            ),
                    ),
                )
            inputBoundary.sendAudio(chunk, { socket.send(payload.toString()) }, sendEnd)
        }

        override suspend fun finish(): AudioStreamingTranscriptResult {
            boundaryScope.cancel()
            try {
                inputBoundary.finish(sendEnd)
                val concludeStart = android.os.SystemClock.elapsedRealtime()
                var concludeUntil = concludeStart + if (finalTranscript.isEmpty()) 15_000 else 2_000
                val maxConcludeUntil = concludeStart + 15_000
                while (android.os.SystemClock.elapsedRealtime() < concludeUntil && android.os.SystemClock.elapsedRealtime() < maxConcludeUntil) {
                    coroutineContext.ensureActive()
                    when (val event = events.poll()) {
                        is GeminiLiveInputEvent.Error -> throw IOException(event.message)
                        GeminiLiveInputEvent.FinalTranscript -> concludeUntil = android.os.SystemClock.elapsedRealtime() + 2_000
                        GeminiLiveInputEvent.Closed -> break
                        null -> kotlinx.coroutines.delay(50)
                    }
                }
                val result = GeminiLiveInputTranscript(dedicatedTranscribe, delivery, transcript, finalTranscript, {}, onChunk)
                return AudioStreamingTranscriptResult(transcript = result.finish())
            } finally {
                inputBoundary.cancel()
                closeSocketIfNeeded(socket, closed)
            }
        }

        override fun cancel() {
            boundaryScope.cancel()
            inputBoundary.cancel()
            closeSocketIfNeeded(socket, closed)
        }
    }
}

private fun buildGeminiAudioPayload(
    model: PresetModelDescriptor,
    prompt: String,
    wavBytes: ByteArray,
    vocabulary: List<String>,
): JSONObject {
    val contentParts = JSONArray()
    if (prompt.isNotBlank() && model.fullName != GeneratedLiveModelCatalog.GEMINI_TRANSCRIBE_BATCH_API_MODEL) {
        contentParts.put(JSONObject().put("text", prompt))
    }
    contentParts.put(
        JSONObject().put(
            "inline_data",
            JSONObject()
                .put("mime_type", "audio/wav")
                .put("data", java.util.Base64.getEncoder().encodeToString(wavBytes)),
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

internal sealed interface GeminiLiveInputEvent {
    data class Error(val message: String) : GeminiLiveInputEvent
    data object FinalTranscript : GeminiLiveInputEvent
    data object Closed : GeminiLiveInputEvent
}

/** A refusal or close before setup completes fails setup at once with Gemini's own cause. */
private fun failPendingSetup(setupReady: kotlinx.coroutines.CompletableDeferred<Unit>, cause: Throwable) {
    if (!setupReady.isCompleted) setupReady.completeExceptionally(cause)
}

internal fun handleGeminiLiveMessage(
    message: String,
    setupReady: kotlinx.coroutines.CompletableDeferred<Unit>,
    events: LinkedBlockingDeque<GeminiLiveInputEvent>,
    transcript: StringBuilder,
    finalTranscript: StringBuilder,
    dedicatedTranscribe: Boolean = false,
    delivery: TranscriptionDelivery? = null,
    onInterim: (String) -> Unit = {},
    onChunk: (String) -> Unit,
) {
    parseGeminiLiveServerFrame(message)?.let { frame ->
        if (frame.setupComplete) {
            if (!setupReady.isCompleted) {
                setupReady.complete(Unit)
            }
        }

        frame.errorReport?.let { report ->
            failPendingSetup(setupReady, GeminiLiveSessionException(GeminiLiveSessionFailure.Server(report)))
            events.offer(GeminiLiveInputEvent.Error(report.text))
            return
        }

        val finalArrived = GeminiLiveInputTranscript(dedicatedTranscribe, delivery, transcript, finalTranscript, onInterim, onChunk)
            .apply(frame.inputTranscript, frame.interimInputTranscript)
        if (finalArrived) {
            events.remove(GeminiLiveInputEvent.FinalTranscript)
            events.offer(GeminiLiveInputEvent.FinalTranscript)
        }
    }
}

private fun shortArrayToLittleEndianBytes(samples: ShortArray): ByteArray {
    val bytes = ByteArray(samples.size * 2)
    var offset = 0
    samples.forEach { sample ->
        bytes[offset++] = (sample.toInt() and 0xFF).toByte()
        bytes[offset++] = ((sample.toInt() shr 8) and 0xFF).toByte()
    }
    return bytes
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

private fun closeSocketIfNeeded(socket: WebSocket, closed: AtomicBoolean) {
    if (closed.compareAndSet(false, true)) {
        socket.close(1000, "done")
        socket.cancel()
    }
}
