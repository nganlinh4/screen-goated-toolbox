package dev.screengoated.toolbox.mobile.translationgummy

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveLifecycleEvent
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveLifecycleFrame
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveLifecyclePolicy
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveServerFrame
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionLifecycle
import dev.screengoated.toolbox.mobile.shared.live.liveUserFailure
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText
import java.io.IOException

/** The microphone could not be opened or stopped delivering audio; a reconnect cannot fix it. */
internal class TranslationGummyMicrophoneUnavailable(cause: Throwable) :
    IOException("Microphone unavailable: ${cause.message ?: cause::class.simpleName}", cause)

internal fun gummyLifecycle() = GeminiLiveSessionLifecycle(
    GeminiLiveLifecyclePolicy.continuous().copy(
        serverIdleTimeoutMs = null,
        rotateAfterMs = null,
        maxReconnectAttempts = 6,
    ),
)

/** The terminal cause worded by the shared failure classifier, naming the feature for unknown causes. */
internal fun gummyFailureSentence(error: Throwable, locale: MobileLocaleText): String =
    liveUserFailure(error).sentence(locale.languageCode(), locale.translationGummyTitle)

internal fun GeminiLiveSessionLifecycle.observeGummyFrame(now: Long, generation: Long, frame: GeminiLiveServerFrame) {
    reduce(now, GeminiLiveLifecycleEvent.Frame(GeminiLiveLifecycleFrame(
        generation = generation,
        contentCount = frame.contentCount,
        turnComplete = frame.turnComplete,
        generationComplete = frame.generationComplete,
        interrupted = frame.interrupted,
    )))
}

/** Serializes retirement with every externally visible effect of its owner. */
internal class TranslationGummyOwner {
    private var generation = 0L

    @Synchronized fun replace(): Long {
        generation = Math.addExact(generation, 1L)
        return generation
    }

    @Synchronized fun isCurrent(owner: Long): Boolean = owner == generation

    @Synchronized fun <T> ifCurrent(owner: Long, action: () -> T): T? =
        if (owner == generation) action() else null
}
