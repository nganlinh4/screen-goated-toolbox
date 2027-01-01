package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveServerFrame

/** How an endpoint shows that it is done with a recording that was sent whole. */
internal enum class LiveListening {
    /** Hears everything before it answers, so its answer marks the end. */
    TURN,

    /** Writes and speaks while it listens, a few seconds behind the sound. */
    CONTINUOUS,
}

/**
 * Decides when a Live model has finished with a recording. Models work through
 * it at their own pace and stay quiet through its pauses, so silence or a fixed
 * deadline cannot mark the end. Times count from the moment the last audio was
 * sent. Port of Windows `src/api/audio/transcription/live_end.rs`; shared cases:
 * parity-fixtures/preset-system/live-recording-end.json.
 */
internal class LiveRecordingEnd(private val listening: LiveListening, audioMs: Long) {
    private val limitMs = SLOWEST_START_MS + audioMs * 3 / 2
    private var lastProgressMs: Long? = null
    private var answeredMs: Long? = null

    /** When the recording counts as finished unless something else arrives first. */
    val endsAtMs: Long
        get() = when (listening) {
            LiveListening.TURN -> answeredMs
            LiveListening.CONTINUOUS -> lastProgressMs?.plus(CONTINUOUS_IDLE_MS)
        }?.coerceAtMost(limitMs) ?: limitMs

    fun observe(frame: GeminiLiveServerFrame, nowMs: Long) = record(
        progress = frame.inputTranscript != null || frame.outputTranscript != null || frame.usageMetadata != null,
        answer = frame.audioParts.isNotEmpty() || frame.visibleTextParts.isNotEmpty() ||
            frame.outputTranscript != null || frame.responseComplete,
        nowMs = nowMs,
    )

    fun record(progress: Boolean, answer: Boolean, nowMs: Long) {
        if (progress) lastProgressMs = nowMs
        if (answer && answeredMs == null) answeredMs = nowMs
    }

    private companion object {
        const val SLOWEST_START_MS = 15_000L

        /** Reports arrive at least every second while a continuous endpoint works. */
        const val CONTINUOUS_IDLE_MS = 2_000L
    }
}
