package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.service.GeminiLiveSocketClient.LiveSocketEvent
import dev.screengoated.toolbox.mobile.service.GeminiTranscriptionRecovery
import dev.screengoated.toolbox.mobile.service.LiveResumption
import dev.screengoated.toolbox.mobile.service.LiveSetupFailure
import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.CHUNK_SIZE
import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.EMPTY_READ_CHECK_COUNT
import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.NORMAL_DURATION_MS
import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.ROTATE_AT_MS
import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.SAMPLES_PER_100MS
import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.SEND_INTERVAL_MS
import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.SILENCE_DURATION_MS
import dev.screengoated.toolbox.mobile.service.MAX_PENDING_LIVE_SAMPLES
import dev.screengoated.toolbox.mobile.service.PendingLiveAudio
import dev.screengoated.toolbox.mobile.service.delayWhileCaptureActive
import dev.screengoated.toolbox.mobile.service.failureCause
import dev.screengoated.toolbox.mobile.service.observeSentAudio
import dev.screengoated.toolbox.mobile.service.reconnectLive
import dev.screengoated.toolbox.mobile.service.recoverRetiredLiveSession
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveReconnectBudget
import dev.screengoated.toolbox.mobile.shared.live.GeminiTranscribeVad
import dev.screengoated.toolbox.mobile.shared.live.liveFailureIsTransient
import java.util.concurrent.LinkedBlockingDeque
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

/** One Gemini Live socket generation of a dictation stream. Windows: `StreamSession`. */
internal interface DictationLink {
    /** What the socket reported, in order; the stream applies the transcripts. */
    val events: LinkedBlockingDeque<LiveSocketEvent>

    /** False when the socket did not take the audio, which then stays replayable. */
    fun sendAudio(samples: ShortArray): Boolean

    fun sendAudioStreamEnd(): Boolean

    /** Stops admitting the socket's callbacks and closes it. */
    fun retire()
}

/**
 * Opens a session that resumes [handle] when given. Returns null when the
 * stream stopped while it opened; throws what refused it.
 */
internal typealias DictationOpener = suspend (handle: String?, stopped: () -> Boolean) -> DictationLink?

/**
 * Preset Gemini Live dictation over replaceable sessions. Port of Windows
 * `run_streaming_loop` and `try_reconnect` (src/api/audio/gemini_live/stream_loop).
 * Captured audio waits in one bounded queue, so a session that drops, refuses
 * audio, rotates or stalls is replaced and the audio it never took replays
 * first at double rate. A dedicated session's settled text stays committed
 * across sessions. Reconnects share one [GeminiLiveReconnectBudget]; a refusal
 * no retry can clear, or a spent budget, ends the stream with its cause.
 * Shared cases: parity-fixtures/gemini-live-session/dictation-reconnect.json.
 */
internal class GeminiLiveDictationStream(
    private val dedicated: Boolean,
    private val transcript: GeminiLiveInputTranscript,
    firstLink: DictationLink,
    private val open: DictationOpener,
    private val nowMs: () -> Long,
    /** Sent after the last captured sound, see [liveClosingSilence]. */
    private val closingSilence: ShortArray = ShortArray(0),
    /** Captured audio no session has taken yet, oldest first. */
    private val pending: PendingLiveAudio = PendingLiveAudio(),
) {
    private enum class Mode { NORMAL, SILENCE, CATCH_UP }

    private val recovery = GeminiTranscriptionRecovery()
    private val vad = GeminiTranscribeVad()
    private val resumption = LiveResumption()
    private val budget = GeminiLiveReconnectBudget(nowMs())
    @Volatile private var link: DictationLink? = firstLink
    @Volatile private var stopped = false
    @Volatile private var cancelled = false
    private var failure: Throwable? = null
    private var lastOpenFailure: Throwable? = null
    private var mode = Mode.NORMAL
    private var modeStartMs = nowMs()
    private var connectionStartedMs = nowMs()
    private var emptyReads = 0

    /** Queues captured audio; past a minute of backlog the oldest is dropped. */
    fun append(samples: ShortArray) {
        pending.append(samples)
    }

    /** The user's stop: [run] returns at its next step and [finish] sends what is still queued. */
    fun stop() {
        stopped = true
    }

    /** Abandons the stream and its session without a result. */
    fun cancel() {
        cancelled = true
        stopped = true
        link?.retire()
        link = null
    }

    /** Runs until [stop]; returns the failure that ended the stream early, if any. */
    suspend fun run(): Throwable? {
        var lastSendMs = nowMs()
        while (!stopped) {
            var current = link ?: break
            if (dedicated && nowMs() - connectionStartedMs >= ROTATE_AT_MS && vad.isSafeGap()) {
                if (!reconnect(current, cause = null)) break
                current = link ?: break
            }
            advanceMode()
            if (nowMs() - lastSendMs >= SEND_INTERVAL_MS) {
                val unsent = sendDue(current)
                lastSendMs = nowMs()
                if (unsent != null) {
                    pending.prepend(unsent)
                    if (!reconnect(current, cause = null)) break
                    continue
                }
            }
            if (dedicated && vad.pollEnd(nowMs()) && !current.sendAudioStreamEnd()) {
                if (!reconnect(current, cause = null)) break
                continue
            }
            if (!drainEvents()) break
            if (!dedicated && emptyReads >= EMPTY_READ_CHECK_COUNT && recovery.shouldReconnect(nowMs())) {
                // A general session that heard speech and a flush but stays silent has stalled.
                if (!reconnect(link ?: break, cause = null)) break
            }
            delay(TICK_MS)
        }
        return failure
    }

    /**
     * After [run]: when a session is still open, sends the queued audio, ends
     * the input and waits briefly for its last finals. Returns the whole
     * transcript, including a phrase the provider had not finalized.
     */
    suspend fun finish(): String {
        link?.let { live ->
            link = null
            val rest = pending.take(Int.MAX_VALUE) + closingSilence
            var offset = 0
            while (offset < rest.size && live.sendAudio(rest.copyOfRange(offset, minOf(offset + CHUNK_SIZE, rest.size)))) {
                offset += CHUNK_SIZE
            }
            live.sendAudioStreamEnd()
            awaitFinals(live)
            live.retire()
        }
        return transcript.finish()
    }

    private fun advanceMode() {
        val elapsed = nowMs() - modeStartMs
        when (mode) {
            Mode.NORMAL -> if (!dedicated && elapsed >= NORMAL_DURATION_MS) enter(Mode.SILENCE)
            Mode.SILENCE -> if (elapsed >= SILENCE_DURATION_MS) {
                recovery.inputFlushed(nowMs())
                enter(Mode.CATCH_UP)
            }
            Mode.CATCH_UP -> if (pending.isEmpty()) enter(Mode.NORMAL)
        }
    }

    private fun enter(next: Mode) {
        mode = next
        modeStartMs = nowMs()
    }

    /** Sends what is due; returns audio a refused send left unsent (empty after a refused speech end), else null. */
    private fun sendDue(current: DictationLink): ShortArray? = when (mode) {
        Mode.NORMAL -> sendFrames(current, pending.take(MAX_PENDING_LIVE_SAMPLES))
        // Captured audio waits in the queue while the silence ends the general model's turn.
        Mode.SILENCE -> if (current.sendAudio(ShortArray(SAMPLES_PER_100MS))) null else ShortArray(0)
        Mode.CATCH_UP -> {
            val audio = pending.take(SAMPLES_PER_100MS * 2)
            when {
                audio.isEmpty() -> null
                !current.sendAudio(audio) -> audio
                else -> {
                    recovery.observeSentAudio(audio)
                    if (speechEndRefused(current, audio)) ShortArray(0) else null
                }
            }
        }
    }

    private fun sendFrames(current: DictationLink, audio: ShortArray): ShortArray? {
        var offset = 0
        while (offset < audio.size) {
            val end = minOf(offset + CHUNK_SIZE, audio.size)
            val chunk = audio.copyOfRange(offset, end)
            // A refused send queued nothing, so that chunk replays with the rest.
            if (!current.sendAudio(chunk)) return audio.copyOfRange(offset, audio.size)
            recovery.observeSentAudio(chunk)
            if (speechEndRefused(current, chunk)) return audio.copyOfRange(end, audio.size)
            offset = end
        }
        return null
    }

    /** A dedicated session ends its input at each completed utterance; true when that message was refused. */
    private fun speechEndRefused(current: DictationLink, sent: ShortArray): Boolean =
        dedicated && vad.observe(sent, nowMs()) && !current.sendAudioStreamEnd()

    /** Applies everything the session reported; false once the stream must end. */
    private suspend fun drainEvents(): Boolean {
        while (true) {
            val current = link ?: return false
            when (val event = current.events.poll() ?: break) {
                LiveSocketEvent.Progress -> delivered()
                is LiveSocketEvent.Transcript -> if (applyTranscript(event.text, event.isFinal)) emptyReads = 0
                is LiveSocketEvent.Resumption -> resumption.handle = event.handle
                LiveSocketEvent.GoAway -> if (dedicated && !reconnect(current, cause = null)) return false
                is LiveSocketEvent.Error, is LiveSocketEvent.Closed -> {
                    val cause = requireNotNull(event.failureCause)
                    // A refused session (quota, revoked key) is not reopened.
                    if (!liveFailureIsTransient(cause)) {
                        failure = cause
                        current.retire()
                        link = null
                        return false
                    }
                    if (!reconnect(current, cause)) return false
                }
            }
        }
        emptyReads++
        return true
    }

    /**
     * Replaces [retiring] within the budget; false once the stream must end
     * (stopped while reconnecting, or failed: [failure] says why). [cause] is
     * what ended the session, null for a planned rotation or a refused send.
     */
    private suspend fun reconnect(retiring: DictationLink, cause: Throwable?): Boolean {
        link = null
        retiring.retire()
        val next = try {
            // Observations the retired socket already delivered still count.
            recoverRetiredLiveSession(
                events = retiring.events,
                onTranscript = { text, isFinal -> applyTranscript(text, isFinal) },
                onResumption = { resumption.handle = it },
                onProgress = ::delivered,
                reconnect = { drainedCause ->
                    reconnectLive(
                        resumption = resumption,
                        budget = budget,
                        cause = drainedCause ?: cause,
                        captureEnded = { stopped },
                        nowMs = nowMs,
                        connect = ::connect,
                        pause = { waitMs -> delayWhileCaptureActive(waitMs) { stopped } },
                        lastFailure = { lastOpenFailure },
                    )
                },
            )
        } catch (abandoned: CancellationException) {
            throw abandoned
        } catch (error: Exception) {
            failure = (error as? LiveSetupFailure)?.cause ?: error
            return false
        }
        if (next == null) return false
        if (cancelled) {
            next.retire()
            return false
        }
        link = next
        enter(Mode.CATCH_UP)
        connectionStartedMs = nowMs()
        emptyReads = 0
        recovery.reset()
        vad.reset()
        // The new provider session starts an empty document.
        if (dedicated) transcript.startProviderSession()
        return true
    }

    /** One open attempt: null after a failure a later attempt may clear, remembered for the report. */
    private suspend fun connect(handle: String?): DictationLink? = try {
        open(handle) { stopped }
    } catch (abandoned: CancellationException) {
        throw abandoned
    } catch (error: Exception) {
        val cause = (error as? LiveSetupFailure)?.cause ?: error
        lastOpenFailure = cause
        if (!liveFailureIsTransient(cause)) throw LiveSetupFailure(cause)
        null
    }

    private fun delivered() {
        recovery.reset()
        budget.sessionDelivered()
    }

    private fun applyTranscript(text: String, isFinal: Boolean): Boolean =
        transcript.apply(final = text.takeIf { isFinal }, interim = text.takeUnless { isFinal })

    /** Matches Windows `stream_loop/tail.rs`: bounded post-stop wait for trailing transcripts. */
    private suspend fun awaitFinals(live: DictationLink) {
        val startMs = nowMs()
        var untilMs = startMs + FINAL_INITIAL_MS
        val maxMs = startMs + FINAL_MAX_MS
        while (nowMs() < minOf(untilMs, maxMs)) {
            when (val event = live.events.poll()) {
                null -> delay(TAIL_POLL_MS)
                is LiveSocketEvent.Transcript -> if (applyTranscript(event.text, event.isFinal)) {
                    untilMs = extendDictationTailDeadline(untilMs, nowMs(), maxMs)
                }
                // The session ended; the text committed so far is the result.
                is LiveSocketEvent.Error, is LiveSocketEvent.Closed -> return
                else -> Unit
            }
        }
    }

    internal companion object {
        const val TICK_MS = 10L
        const val TAIL_POLL_MS = 50L
        const val FINAL_INITIAL_MS = 1_200L
        const val FINAL_EXTENSION_MS = 700L
        const val FINAL_MAX_MS = 5_000L

        fun extendDictationTailDeadline(currentMs: Long, nowMs: Long, maxMs: Long): Long =
            maxOf(currentMs, nowMs + FINAL_EXTENSION_MS).coerceAtMost(maxMs)
    }
}
