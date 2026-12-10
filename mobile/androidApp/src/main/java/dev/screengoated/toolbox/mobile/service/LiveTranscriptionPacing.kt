package dev.screengoated.toolbox.mobile.service

/**
 * Send pacing shared by the Gemini Live transcription streams (realtime
 * transcription and preset dictation). Values match Windows
 * `run_streaming_loop` (src/api/audio/gemini_live/stream_loop.rs) and
 * `ROTATE_AT` (src/api/gemini_transcribe.rs).
 */
internal object LiveTranscriptionPacing {
    /** A dedicated session rotates at a speech gap before the provider's session limit. */
    const val ROTATE_AT_MS = 540_000L
    /** A general Live model hears this much audio, then [SILENCE_DURATION_MS] of silence to end its turn. */
    const val NORMAL_DURATION_MS = 20_000L
    const val SILENCE_DURATION_MS = 2_000L
    const val SAMPLES_PER_100MS = 1_600
    const val CHUNK_SIZE = 1_600
    const val SEND_INTERVAL_MS = 100L
    /** Polls without a transcript before a stalled general session may be replaced. */
    const val EMPTY_READ_CHECK_COUNT = 50
    const val AUDIO_STREAM_END_MESSAGE = "{\"realtimeInput\":{\"audioStreamEnd\":true}}"
}
