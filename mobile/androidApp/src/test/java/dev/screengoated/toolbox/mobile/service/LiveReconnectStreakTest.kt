package dev.screengoated.toolbox.mobile.service

import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveBackoffPolicy
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveReconnectBudget
import dev.screengoated.toolbox.mobile.shared.live.liveUserFailure
import java.io.IOException
import java.util.concurrent.LinkedBlockingDeque
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reconnects of one realtime transcription stream share a failure streak, as
 * on Windows (`ReconnectBudget`, src/api/audio/live_reconnect.rs).
 */
class LiveReconnectStreakTest {
    private val attempts = GeminiLiveReconnectBudget.LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS

    @Test
    fun sessionsThatOpenThenCloseShareOneBoundedBackoff() = runBlocking {
        var nowMs = 0L
        val budget = GeminiLiveReconnectBudget(nowMs)
        val pauses = mutableListOf<Long>()
        var reconnects = 0
        var lastClose: Throwable? = null
        val exhausted = runCatching {
            while (true) {
                // Each replacement opens, then Gemini closes it with an outage a second later.
                nowMs += 1_000
                lastClose = GeminiLiveClosed.of(1011, "Internal error encountered.")
                reconnectForTest(budget = budget, cause = lastClose, nowMs = { nowMs }, pause = {
                    pauses += it
                    nowMs += it
                }) { "session" }
                reconnects++
            }
        }.exceptionOrNull()

        assertEquals(attempts, reconnects)
        val backoff = GeminiLiveBackoffPolicy()
        assertEquals((0 until attempts - 1).map(backoff::delayMs), pauses)
        // The user sees what ended the last session, not a generic lifecycle reason.
        assertSame(lastClose, exhausted)
        assertEquals(FailureKind.PROVIDER_OUTAGE, liveUserFailure(exhausted!!).kind)
    }

    @Test
    fun sessionsThatDeliverResultsKeepReconnectingImmediately() = runBlocking {
        val budget = GeminiLiveReconnectBudget(0)
        val pauses = mutableListOf<Long>()
        repeat(attempts * 3) {
            budget.sessionDelivered()
            val cause = GeminiLiveClosed.of(1011, "Internal error encountered.")
            assertEquals("session", reconnectForTest(budget = budget, cause = cause, pause = { pauses += it }) { "session" })
        }
        assertTrue(pauses.isEmpty())
    }

    @Test
    fun exhaustedOpensReportTheLastOpenFailure() = runBlocking {
        val close = GeminiLiveClosed.of(1011, "Internal error encountered.")
        val timeouts = (1..attempts).map { IOException("Gemini Live setup timed out ($it)") }
        var opens = 0
        val exhausted = runCatching {
            reconnectForTest<String>(cause = close, lastFailure = { timeouts[opens - 1] }) {
                opens++
                null
            }
        }.exceptionOrNull()
        assertEquals(attempts, opens)
        assertSame(timeouts.last(), exhausted)
    }

    @Test
    fun aDrainedCloseIsTheCauseOfARotationThatCannotReconnect() = runBlocking {
        val queue = LinkedBlockingDeque<GeminiLiveSocketClient.LiveSocketEvent>()
        val close = GeminiLiveClosed.of(1011, "Internal error encountered.")
        queue.add(GeminiLiveSocketClient.LiveSocketEvent.Closed(close))
        var received: Throwable? = null
        recoverRetiredLiveSession(queue, { _, _ -> }, {}, {}, reconnect = { received = it })
        assertSame(close, received)
    }
}
