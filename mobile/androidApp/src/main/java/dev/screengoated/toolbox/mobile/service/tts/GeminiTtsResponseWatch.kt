package dev.screengoated.toolbox.mobile.service.tts

import dev.screengoated.toolbox.mobile.shared.failure.FailureKind

/** How long Gemini may take to start answering once the text is sent. */
internal const val GEMINI_TTS_FIRST_RESPONSE_TIMEOUT_MS = 20_000L

/** How long a started response may go without another message. */
internal const val GEMINI_TTS_RESPONSE_IDLE_TIMEOUT_MS = 15_000L

/**
 * Bounds the wait for Gemini's answer: a connection that falls silent fails
 * the request instead of holding the speech queue, while a long response that
 * keeps streaming is never cut off. Times are monotonic milliseconds. Port of
 * Windows `ResponseWatch` (src/api/tts/worker/gemini.rs); shared cases in
 * parity-fixtures/tts-runtime/gemini-response-watch.json.
 */
internal class GeminiTtsResponseWatch(textSentAtMs: Long) {
    private var lastMessageAtMs = textSentAtMs
    private var answered = false

    fun messageReceived(nowMs: Long) {
        lastMessageAtMs = nowMs
        answered = true
    }

    /** The timeout failure once the current wait has run out. */
    fun timedOut(nowMs: Long): ProviderAudioEvent.Error? {
        val (limitMs, waitingFor) = if (answered) {
            GEMINI_TTS_RESPONSE_IDLE_TIMEOUT_MS to "the rest of the audio"
        } else {
            GEMINI_TTS_FIRST_RESPONSE_TIMEOUT_MS to "a response"
        }
        if (nowMs - lastMessageAtMs < limitMs) return null
        return ProviderAudioEvent.Error(
            message = "Gemini TTS timed out after ${limitMs / 1_000}s waiting for $waitingFor",
            kind = FailureKind.TIMEOUT,
        )
    }
}
