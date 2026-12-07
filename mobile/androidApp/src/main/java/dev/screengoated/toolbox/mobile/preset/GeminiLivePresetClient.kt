package dev.screengoated.toolbox.mobile.preset

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.core.graphics.scale
import dev.screengoated.toolbox.mobile.model.TtsDefaults
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveMediaResolution
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionException
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionFailure
import dev.screengoated.toolbox.mobile.shared.live.GeneratedLiveModelCatalog
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSetupSpec
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveTranscriptionMode
import dev.screengoated.toolbox.mobile.shared.live.buildGeminiLiveSetup
import dev.screengoated.toolbox.mobile.shared.live.geminiLiveWebSocketRequest
import dev.screengoated.toolbox.mobile.shared.live.parseGeminiLiveServerFrame
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.ensureActive
import kotlin.coroutines.coroutineContext
import okhttp3.OkHttpClient
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.util.concurrent.LinkedBlockingDeque
import java.util.concurrent.atomic.AtomicReference

private const val STILL_FRAME_STREAM_COUNT = 4
private const val STILL_FRAME_INTERVAL_MS = 500L

internal sealed interface GeminiLivePresetEvent {
    data class Chunk(val text: String) : GeminiLivePresetEvent
    data class Error(val message: String) : GeminiLivePresetEvent
    data object Complete : GeminiLivePresetEvent
    data object Closed : GeminiLivePresetEvent
}

internal suspend fun OkHttpClient.streamGeminiLiveText(
    model: PresetModelDescriptor,
    apiKey: String,
    prompt: String,
    inputText: String,
    onChunk: (String) -> Unit,
): String {
    return streamGeminiLive(
        model = model,
        apiKey = apiKey,
        systemInstruction = prompt,
        image = null,
        inputText = inputText,
        onChunk = onChunk,
    )
}

internal suspend fun OkHttpClient.streamGeminiLiveVision(
    model: PresetModelDescriptor,
    apiKey: String,
    prompt: String,
    imageBytes: ByteArray,
    mimeType: String,
    onChunk: (String) -> Unit,
): String {
    return streamGeminiLive(
        model = model,
        apiKey = apiKey,
        systemInstruction = "",
        image = imageBytes to mimeType,
        inputText = prompt,
        onChunk = onChunk,
    )
}

private suspend fun OkHttpClient.streamGeminiLive(
    model: PresetModelDescriptor,
    apiKey: String,
    systemInstruction: String,
    image: Pair<ByteArray, String>?,
    inputText: String,
    onChunk: (String) -> Unit,
): String = withContext(Dispatchers.IO) {
    if (apiKey.isBlank()) throw IOException("NO_API_KEY:google")

    val events = LinkedBlockingDeque<GeminiLivePresetEvent>()
    val requireInteractionIdle = GeneratedLiveModelCatalog.endpointProfile(model.fullName)
        ?.requireInteractionIdle == true
    val setupReady = CompletableDeferred<Unit>()
    val closeCause = AtomicReference<IOException?>(null)
    val socket = newWebSocket(
        geminiLiveWebSocketRequest(apiKey),
        object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                webSocket.send(buildGeminiLivePresetSetup(model.fullName, systemInstruction))
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                handleGeminiLivePresetMessage(text, setupReady, events, requireInteractionIdle)
            }

            override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                handleGeminiLivePresetMessage(bytes.utf8(), setupReady, events, requireInteractionIdle)
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                if (!setupReady.isCompleted) {
                    setupReady.completeExceptionally(t)
                }
                events.offer(GeminiLivePresetEvent.Error(t.message ?: "Gemini Live websocket failed."))
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) = closed(code, reason)

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = closed(code, reason)

            /** A close keeps Gemini's reason, which names a quota or a rejected key. */
            private fun closed(code: Int, reason: String) {
                val cause = GeminiLiveClosed.of(code, reason)
                closeCause.compareAndSet(null, cause)
                if (!setupReady.isCompleted) setupReady.completeExceptionally(cause)
                events.offer(GeminiLivePresetEvent.Closed)
            }
        },
    )

    withOwnedGeminiLivePresetSocket(socket) {
        withTimeout(20_000) { setupReady.await() }
        image?.let { (bytes, mimeType) ->
            val payloads = buildGeminiLiveImagePayloads(bytes, mimeType)
            for ((index, payload) in payloads.withIndex()) {
                if (!socket.send(payload)) {
                    throw IOException("Gemini Live image payload was rejected.")
                }
                if (index + 1 < payloads.size) delay(STILL_FRAME_INTERVAL_MS)
            }
        }
        if (!socket.send(buildGeminiLiveTextPayload(inputText))) {
            throw IOException("Gemini Live text payload was rejected.")
        }

        val fullContent = StringBuilder()
        val responseStarted = System.nanoTime()
        fun nowMillis() = (System.nanoTime() - responseStarted) / 1_000_000L
        val progress = GeminiLivePresetResponseState(GeminiLivePresetResponsePolicy.finite(), requireInteractionIdle, 0)
        while (true) {
            val event = awaitGeminiLivePresetEvent(events, progress.remainingMillis(nowMillis()))
            coroutineContext.ensureActive()
            var complete = false
            var closed = false
            when (event) {
                is GeminiLivePresetEvent.Chunk -> {
                    if (event.text.isNotEmpty()) {
                        progress.observeText(nowMillis(), event.text)
                        fullContent.append(event.text)
                        coroutineContext.ensureActive()
                        onChunk(event.text)
                    }
                }
                is GeminiLivePresetEvent.Error -> throw IOException(event.message)
                GeminiLivePresetEvent.Complete -> complete = true
                GeminiLivePresetEvent.Closed -> closed = true
                null -> Unit
            }
            when (progress.outcome(nowMillis(), complete, closed)) {
                GeminiLivePresetWaitOutcome.PENDING -> Unit
                GeminiLivePresetWaitOutcome.COMPLETE -> break
                GeminiLivePresetWaitOutcome.FIRST_OUTPUT_TIMEOUT -> throw IOException("Gemini Live websocket timed out before producing output.")
                GeminiLivePresetWaitOutcome.HARD_TIMEOUT -> throw IOException("Response did not reach interaction idle before deadline.")
                GeminiLivePresetWaitOutcome.CLOSED ->
                    throw IOException("Gemini Live websocket closed before response completion.", closeCause.get())
                GeminiLivePresetWaitOutcome.FAILED -> throw IOException("Finite response lifecycle failed.")
            }
        }
        if (fullContent.isBlank()) throw IOException("Gemini Live completed without nonblank output.")
        fullContent.toString()
    }
}

private fun buildGeminiLivePresetSetup(
    model: String,
    systemInstruction: String,
): String {
    val trimmedInstruction = systemInstruction.trim()
    val instruction = trimmedInstruction.takeIf(String::isNotEmpty)?.let {
        "$it IMPORTANT: You must respond as fast as possible. Be concise and direct."
    }
    return buildGeminiLiveSetup(
        GeminiLiveSetupSpec(
            apiModel = model,
            mediaResolution = GeminiLiveMediaResolution.LOW,
            voiceName = TtsDefaults.DEFAULT_TTS_GEMINI_VOICE,
            systemInstruction = instruction,
            transcriptionMode = GeminiLiveTranscriptionMode.OUTPUT,
        ),
    ).toString()
}

private fun buildGeminiLiveTextPayload(text: String): String {
    return JSONObject()
        .put("realtimeInput", JSONObject().put("text", text))
        .toString()
}

private fun buildGeminiLiveImagePayloads(
    imageBytes: ByteArray,
    mimeType: String,
): List<String> {
    val frame = buildGeminiLiveStillFrame(imageBytes, mimeType)
    val payload = JSONObject()
        .put(
            "realtimeInput",
            JSONObject().put(
                "video",
                JSONObject()
                    .put("mimeType", frame.second)
                    .put("data", Base64.encodeToString(frame.first, Base64.NO_WRAP)),
            ),
        )
        .toString()

    return List(STILL_FRAME_STREAM_COUNT) { payload }
}

private fun buildGeminiLiveStillFrame(
    imageBytes: ByteArray,
    mimeType: String,
): Pair<ByteArray, String> {
    val bitmap = BitmapFactory.decodeByteArray(imageBytes, 0, imageBytes.size)
        ?: return imageBytes to mimeType
    val (width, height) = geminiLiveStillFrameSize(bitmap.width, bitmap.height)
    val scaled = if (width == bitmap.width && height == bitmap.height) bitmap
        else bitmap.scale(width, height)
    val jpegBytes = PreparedImageBytes.encodeJpeg(scaled)
    if (scaled !== bitmap) {
        scaled.recycle()
    }
    bitmap.recycle()
    return jpegBytes to "image/jpeg"
}

internal fun handleGeminiLivePresetMessage(
    message: String,
    setupReady: CompletableDeferred<Unit>,
    events: LinkedBlockingDeque<GeminiLivePresetEvent>,
    requireInteractionIdle: Boolean = false,
) {
    parseGeminiLiveServerFrame(message)?.let { frame ->
        frame.errorReport?.let { report ->
            if (!setupReady.isCompleted) {
                setupReady.completeExceptionally(GeminiLiveSessionException(GeminiLiveSessionFailure.Server(report)))
            }
            events.offer(GeminiLivePresetEvent.Error(report.text))
            return
        }
        if (frame.setupComplete) {
            if (!setupReady.isCompleted) {
                setupReady.complete(Unit)
            }
            return
        }

        val outputText = frame.outputTranscript
        if (outputText != null) {
            events.offer(GeminiLivePresetEvent.Chunk(outputText))
            if (frame.finiteResponseComplete(requireInteractionIdle)) {
                events.offer(GeminiLivePresetEvent.Complete)
            }
            return
        }

        frame.visibleTextParts.forEach { text ->
            events.offer(GeminiLivePresetEvent.Chunk(text))
        }
        if (frame.finiteResponseComplete(requireInteractionIdle)) {
            events.offer(GeminiLivePresetEvent.Complete)
        }
    }
}

private object PreparedImageBytes {
    fun encodeJpeg(bitmap: Bitmap): ByteArray {
        return java.io.ByteArrayOutputStream().use { output ->
            bitmap.compress(Bitmap.CompressFormat.JPEG, 90, output)
            output.toByteArray()
        }
    }
}
