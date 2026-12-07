package dev.screengoated.toolbox.mobile.service

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionException
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionFailure
import dev.screengoated.toolbox.mobile.shared.live.liveFailureIsTransient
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

/** Throws what ended the socket when a fresh session cannot clear it (quota, key, model). */
internal fun GeminiLiveSocketClient.LiveSocketEvent.throwIfFinal() {
    when (this) {
        is GeminiLiveSocketClient.LiveSocketEvent.Error ->
            if (!report.isTransient) throw GeminiLiveSessionException(GeminiLiveSessionFailure.Server(report))
        is GeminiLiveSocketClient.LiveSocketEvent.Closed -> if (!liveFailureIsTransient(cause)) throw cause
        else -> Unit
    }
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

/** Deliver admitted observations before reconnecting a retired socket generation. */
internal suspend fun <T> recoverRetiredLiveSession(
    events: LinkedBlockingDeque<GeminiLiveSocketClient.LiveSocketEvent>,
    onTranscript: (String, Boolean) -> Unit,
    onResumption: (String) -> Unit,
    onProgress: () -> Unit,
    reconnect: suspend () -> T?,
): T? {
    while (true) {
        when (val event = events.poll() ?: break) {
            is GeminiLiveSocketClient.LiveSocketEvent.Transcript -> onTranscript(event.text, event.isFinal)
            is GeminiLiveSocketClient.LiveSocketEvent.Resumption -> onResumption(event.handle)
            GeminiLiveSocketClient.LiveSocketEvent.Progress -> onProgress()
            is GeminiLiveSocketClient.LiveSocketEvent.Error,
            is GeminiLiveSocketClient.LiveSocketEvent.Closed,
            -> event.throwIfFinal()
            GeminiLiveSocketClient.LiveSocketEvent.GoAway -> Unit
        }
    }
    return reconnect()
}

/** Attempts a resumed connection once, then abandons that handle before a fresh setup. */
internal suspend fun <T> reconnectLive(
    resumption: LiveResumption,
    attempts: Int,
    captureEnded: () -> Boolean,
    connect: suspend (String?) -> T?,
    pause: suspend (Int) -> Unit,
    lastFailure: () -> Throwable? = { null },
): T? {
    repeat(attempts) { attempt ->
        if (captureEnded()) return null
        val handle = resumption.handle.takeIf { attempt == 0 }
        val next = try {
            connect(handle)
        } catch (error: LiveSetupFailure) {
            if (handle == null || error.retryable) throw error
            null
        }
        if (next != null) return next
        if (attempt == 0) resumption.handle = null
        if (captureEnded()) return null
        if (attempt + 1 < attempts) pause(attempt)
    }
    if (captureEnded()) return null
    throw IOException("Live transcription could not reconnect", lastFailure())
}
