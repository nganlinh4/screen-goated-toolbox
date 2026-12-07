package dev.screengoated.toolbox.mobile.service.tts

import dev.screengoated.toolbox.mobile.model.MobileTtsMethod
import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.failure.UserFailure

/**
 * One notice per failed speech request, without repeating the same cause for
 * every queued request of an auto-speak or read-aloud run. Port of the Windows
 * `FailureNotices` (`src/api/tts/player/failure_notice.rs`); the player thread
 * is its only caller.
 */
internal class TtsFailureNotices {
    private var last: Triple<FailureKind, String?, Long>? = null

    /** Whether [failure] at [nowMs] is news rather than a repeat of what is already on screen. */
    fun admit(failure: UserFailure, nowMs: Long): Boolean {
        val repeated = last?.let { (kind, provider, at) ->
            kind == failure.kind && provider == failure.provider && nowMs - at < REPEAT_GAP_MS
        } == true
        last = Triple(failure.kind, failure.provider, nowMs)
        return !repeated
    }

    /** Speech played again, so the next failure is news. */
    fun played() {
        last = null
    }

    companion object {
        /**
         * A cause that keeps repeating within this gap of its last occurrence
         * is already on screen; a new attempt after a quiet spell is shown again.
         */
        const val REPEAT_GAP_MS = 10_000L
    }
}

/**
 * The failure as the user should hear about it (Windows `tts::failure::classify`):
 * attributed to the TTS provider that failed, with the worker's kind where it
 * knows better than the error text.
 */
internal fun ttsUserFailure(event: ProviderAudioEvent.Error, method: MobileTtsMethod): UserFailure {
    val failure = UserFailure.fromText(event.message).at(method.failureProvider())
    return event.kind?.let { failure.copy(kind = it) } ?: failure
}

/** A provider failure event; a thrown cause's type names the kind when its text names none. */
internal fun providerErrorEvent(error: Throwable, fallback: String): ProviderAudioEvent.Error =
    ProviderAudioEvent.Error(
        message = error.message ?: fallback,
        kind = UserFailure.fromThrowable(error).kind.takeUnless { it == FailureKind.OTHER },
    )

private fun MobileTtsMethod.failureProvider(): String = when (this) {
    MobileTtsMethod.GEMINI_LIVE -> "google"
    MobileTtsMethod.EDGE_TTS -> "edge-tts"
    MobileTtsMethod.GOOGLE_TRANSLATE -> "google-gtx"
}
