package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.AUDIO_STREAM_END_MESSAGE
import dev.screengoated.toolbox.mobile.service.buildGeminiS2sAudioPayload
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveHttpFailure
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveServerFrame
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionException
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionFailure
import dev.screengoated.toolbox.mobile.shared.live.GeneratedLiveModelCatalog
import dev.screengoated.toolbox.mobile.shared.live.geminiLiveWebSocketRequest
import dev.screengoated.toolbox.mobile.shared.live.parseGeminiLiveServerFrame
import java.io.IOException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.channels.onClosed
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString

/** Sends a finished recording to a Live model as fast as the connection takes it and returns its transcript. */
internal suspend fun transcribeRecordingWithGeminiLive(
    httpClient: OkHttpClient,
    model: String,
    apiKey: String,
    samples: ShortArray,
    nowMs: () -> Long = android.os.SystemClock::elapsedRealtime,
    onChunk: (String) -> Unit,
): String {
    if (apiKey.isBlank()) throw IOException("NO_API_KEY:google")
    val manualActivity = GeneratedLiveModelCatalog.endpointProfile(model)?.protocol == "native-audio"
    val frames = Channel<GeminiLiveServerFrame>(Channel.UNLIMITED)
    val socket = httpClient.newWebSocket(
        geminiLiveWebSocketRequest(apiKey),
        LiveFrameListener(geminiLiveInputSetup(model, manualActivity, vocabulary = emptyList()), frames),
    )
    try {
        return GeminiLiveRecording(
            manualActivity = manualActivity,
            frames = frames,
            send = socket::send,
            queuedBytes = socket::queueSize,
            nowMs = nowMs,
            onChunk = onChunk,
        ).transcribe(samples, liveClosingSilence(model))
    } finally {
        socket.close(1000, "done")
        socket.cancel()
    }
}

/** Port of Windows `src/api/audio/transcription/live_recording.rs`. */
internal class GeminiLiveRecording(
    private val manualActivity: Boolean,
    /** What the server sent; closed with the cause that ended the session. */
    private val frames: ReceiveChannel<GeminiLiveServerFrame>,
    private val send: (String) -> Boolean,
    private val queuedBytes: () -> Long,
    private val nowMs: () -> Long,
    onChunk: (String) -> Unit,
) {
    private val transcript = GeminiLiveInputTranscript(
        dedicated = false,
        delivery = null,
        transcript = StringBuilder(),
        finalTranscript = StringBuilder(),
        onInterim = {},
        onChunk = onChunk,
    )

    suspend fun transcribe(samples: ShortArray, closingSilence: ShortArray): String {
        withTimeout(SETUP_TIMEOUT_MS) {
            do {
                val ready = frames.receive().setupComplete
            } while (!ready)
        }
        val end = LiveRecordingEnd(
            if (manualActivity) LiveListening.TURN else LiveListening.CONTINUOUS,
            audioMs = samples.size / SAMPLES_PER_MS,
        )
        upload(samples + closingSilence, end)
        val sentMs = nowMs()
        while (true) {
            val frame = withTimeoutOrNull(end.endsAtMs - (nowMs() - sentMs)) { frames.receive() } ?: break
            observe(frame, end, nowMs() - sentMs)
        }
        return transcript.finish()
    }

    /** Returns once the connection has taken everything. */
    private suspend fun upload(samples: ShortArray, end: LiveRecordingEnd) {
        if (manualActivity) sendMessage("""{"realtimeInput":{"activityStart":{}}}""")
        for (start in samples.indices step CHUNK_SAMPLES) {
            sendMessage(buildGeminiS2sAudioPayload(samples.copyOfRange(start, minOf(start + CHUNK_SAMPLES, samples.size))))
            drainWhileQueued(MAX_QUEUED_BYTES, end)
        }
        sendMessage(if (manualActivity) """{"realtimeInput":{"activityEnd":{}}}""" else AUDIO_STREAM_END_MESSAGE)
        drainWhileQueued(0, end)
    }

    private suspend fun sendMessage(message: String) {
        if (send(message)) return
        // The socket has failed; what ended it follows at once.
        withTimeoutOrNull(REFUSAL_WAIT_MS) { while (true) frames.receive() }
        throw IOException("Gemini Live refused the recording.")
    }

    /** Reads what has arrived, until at most [allowedBytes] still wait for the connection. */
    private suspend fun drainWhileQueued(allowedBytes: Long, end: LiveRecordingEnd) {
        while (true) {
            while (true) {
                val arrived = frames.tryReceive().onClosed { throw it ?: IOException("Gemini Live closed.") }
                observe(arrived.getOrNull() ?: break, end, nowMs = 0)
            }
            if (queuedBytes() <= allowedBytes) return
            delay(QUEUE_POLL_MS)
        }
    }

    private fun observe(frame: GeminiLiveServerFrame, end: LiveRecordingEnd, nowMs: Long) {
        end.observe(frame, nowMs)
        transcript.apply(frame.inputTranscript, interim = null)
    }

    private companion object {
        const val SETUP_TIMEOUT_MS = 20_000L
        const val REFUSAL_WAIT_MS = 1_000L
        const val SAMPLES_PER_MS = 16L

        /** 100 ms of 16 kHz mono sound. */
        const val CHUNK_SAMPLES = 1_600

        /** OkHttp closes a socket that has 16 MiB waiting. */
        const val MAX_QUEUED_BYTES = 1L shl 20
        const val QUEUE_POLL_MS = 10L
    }
}

private class LiveFrameListener(
    private val setupPayload: String,
    private val frames: Channel<GeminiLiveServerFrame>,
) : WebSocketListener() {
    override fun onOpen(webSocket: WebSocket, response: Response) {
        if (!webSocket.send(setupPayload)) frames.close(IOException("Live setup write failed"))
    }

    override fun onMessage(webSocket: WebSocket, text: String) {
        val frame = parseGeminiLiveServerFrame(text) ?: return
        val refusal = frame.errorReport
        if (refusal != null) {
            frames.close(GeminiLiveSessionException(GeminiLiveSessionFailure.Server(refusal)))
        } else {
            frames.trySend(frame)
        }
    }

    override fun onMessage(webSocket: WebSocket, bytes: ByteString) = onMessage(webSocket, bytes.utf8())

    override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
        frames.close(GeminiLiveClosed.of(code, reason))
    }

    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
        frames.close(response?.code?.let { GeminiLiveHttpFailure(it, t) } ?: t)
    }
}
