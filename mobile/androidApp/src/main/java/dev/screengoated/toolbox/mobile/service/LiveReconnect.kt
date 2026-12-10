package dev.screengoated.toolbox.mobile.service

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveReconnectBudget
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionException
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionFailure
import dev.screengoated.toolbox.mobile.shared.live.liveFailureIsTransient
import dev.screengoated.toolbox.mobile.shared.live.parseGeminiLiveServerFrame
import java.io.IOException
import java.util.concurrent.LinkedBlockingDeque
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.delay

internal class LiveResumption(var handle: String? = null)

/** Gemini refused or dropped a session before setup completed; its cause decides whether to retry. */
internal class LiveSetupFailure(cause: Throwable) : IOException(cause.message, cause) {
    val retryable: Boolean = liveFailureIsTransient(cause)
}

internal fun sendLiveSetup(setup: CompletableDeferred<Unit>, send: () -> Boolean) {
    if (!send()) setup.completeExceptionally(IOException("Live setup write failed"))
}

/** A close or transport failure: it fails a pending setup, and later ends the active socket. */
internal fun closeLiveSocket(
    setup: CompletableDeferred<Unit>,
    events: LinkedBlockingDeque<GeminiLiveSocketClient.LiveSocketEvent>,
    cause: Throwable,
) {
    if (!setup.isCompleted) setup.completeExceptionally(LiveSetupFailure(cause))
    events.offer(GeminiLiveSocketClient.LiveSocketEvent.Closed(cause))
}

/**
 * Turns one Live transcription server message into socket events, in the
 * order Windows observes a frame: delivery, resumption, transcript, goAway.
 * A server error before setup fails the setup with its typed cause.
 */
internal fun offerLiveServerFrame(
    message: String,
    events: LinkedBlockingDeque<GeminiLiveSocketClient.LiveSocketEvent>,
    setupReady: CompletableDeferred<Unit>,
) {
    val frame = parseGeminiLiveServerFrame(message) ?: return
    frame.errorReport?.let { report ->
        if (!setupReady.isCompleted) {
            setupReady.completeExceptionally(
                LiveSetupFailure(GeminiLiveSessionException(GeminiLiveSessionFailure.Server(report))),
            )
        }
        events.offer(GeminiLiveSocketClient.LiveSocketEvent.Error(report))
        return
    }
    if (frame.contentCount > 0 || frame.responseComplete || frame.interrupted) {
        events.offer(GeminiLiveSocketClient.LiveSocketEvent.Progress)
    }
    frame.sessionResumption?.takeIf { it.resumable }?.handle?.let {
        events.offer(GeminiLiveSocketClient.LiveSocketEvent.Resumption(it))
    }
    if (frame.inputTranscript != null) {
        events.offer(GeminiLiveSocketClient.LiveSocketEvent.Transcript(frame.inputTranscript, isFinal = true))
    } else if (frame.interimInputTranscript != null) {
        events.offer(GeminiLiveSocketClient.LiveSocketEvent.Transcript(frame.interimInputTranscript, isFinal = false))
    }
    if (frame.goAway) {
        events.offer(GeminiLiveSocketClient.LiveSocketEvent.GoAway)
    }
    if (frame.setupComplete && !setupReady.isCompleted) {
        setupReady.complete(Unit)
    }
}

/** Throws what ended the socket when a fresh session cannot clear it (quota, key, model). */
internal fun GeminiLiveSocketClient.LiveSocketEvent.throwIfFinal() {
    val cause = failureCause ?: return
    if (!liveFailureIsTransient(cause)) throw cause
}

/** What ended a session, as the error a user would see if it cannot be replaced. */
internal val GeminiLiveSocketClient.LiveSocketEvent.failureCause: Throwable?
    get() = when (this) {
        is GeminiLiveSocketClient.LiveSocketEvent.Error ->
            GeminiLiveSessionException(GeminiLiveSessionFailure.Server(report))
        is GeminiLiveSocketClient.LiveSocketEvent.Closed -> cause
        else -> null
    }

/** Serializes whole callback admission against retirement of one socket generation. */
internal class LiveEventInbox {
    val events = LinkedBlockingDeque<GeminiLiveSocketClient.LiveSocketEvent>()
    private var retired = false

    @Synchronized fun admit(callback: () -> Unit) {
        if (!retired) callback()
    }

    @Synchronized fun retire() { retired = true }
}

internal suspend fun delayWhileCaptureActive(millis: Long, captureEnded: () -> Boolean) {
    var remaining = millis
    while (remaining > 0 && !captureEnded()) {
        val step = minOf(remaining, 100L)
        delay(step)
        remaining -= step
    }
}

internal suspend fun awaitLiveSetup(setup: CompletableDeferred<Unit>, captureEnded: () -> Boolean): Boolean {
    while (!setup.isCompleted) {
        if (captureEnded()) return false
        delay(100)
    }
    setup.await()
    return !captureEnded()
}

/**
 * Deliver admitted observations before reconnecting a retired socket
 * generation. [reconnect] receives the last recoverable failure the retired
 * socket reported, if any.
 */
internal suspend fun <T> recoverRetiredLiveSession(
    events: LinkedBlockingDeque<GeminiLiveSocketClient.LiveSocketEvent>,
    onTranscript: (String, Boolean) -> Unit,
    onResumption: (String) -> Unit,
    onProgress: () -> Unit,
    reconnect: suspend (Throwable?) -> T?,
): T? {
    var drainedCause: Throwable? = null
    while (true) {
        when (val event = events.poll() ?: break) {
            is GeminiLiveSocketClient.LiveSocketEvent.Transcript -> onTranscript(event.text, event.isFinal)
            is GeminiLiveSocketClient.LiveSocketEvent.Resumption -> onResumption(event.handle)
            GeminiLiveSocketClient.LiveSocketEvent.Progress -> onProgress()
            is GeminiLiveSocketClient.LiveSocketEvent.Error,
            is GeminiLiveSocketClient.LiveSocketEvent.Closed,
            -> {
                event.throwIfFinal()
                drainedCause = event.failureCause
            }
            GeminiLiveSocketClient.LiveSocketEvent.GoAway -> Unit
        }
    }
    return reconnect(drainedCause)
}

/**
 * Reopens a Live transcription session, or throws the real cause once a
 * failure retrying cannot fix appears or sessions keep failing until [budget],
 * which spans sessions that open and then fail again, is spent. [cause] is
 * what ended the current session (null for a planned rotation). A resumed
 * attempt that fails abandons its handle, so later attempts open fresh.
 * Port of Windows `try_reconnect` (src/api/realtime_audio/transcription/reconnect.rs).
 */
internal suspend fun <T> reconnectLive(
    resumption: LiveResumption,
    budget: GeminiLiveReconnectBudget,
    cause: Throwable?,
    captureEnded: () -> Boolean,
    nowMs: () -> Long,
    connect: suspend (String?) -> T?,
    pause: suspend (Long) -> Unit,
    lastFailure: () -> Throwable? = { null },
): T? {
    var lastError = cause
    while (true) {
        if (captureEnded()) return null
        // Sessions kept ending; report the last real cause.
        val waitMs = budget.nextOpen(nowMs()) ?: throw (lastError ?: GeminiLiveClosed.of(null, null))
        if (waitMs > 0) pause(waitMs)
        if (captureEnded()) return null
        val handle = resumption.handle
        resumption.handle = null
        var rejectedResume: LiveSetupFailure? = null
        val next = try {
            connect(handle)
        } catch (error: LiveSetupFailure) {
            // A rejected resumption handle is not fatal: the next attempt opens fresh.
            if (handle == null) throw error
            rejectedResume = error
            null
        }
        if (next != null) {
            resumption.handle = handle
            budget.opened(nowMs())
            return next
        }
        if (captureEnded()) return null
        lastError = rejectedResume ?: lastFailure() ?: lastError
    }
}
