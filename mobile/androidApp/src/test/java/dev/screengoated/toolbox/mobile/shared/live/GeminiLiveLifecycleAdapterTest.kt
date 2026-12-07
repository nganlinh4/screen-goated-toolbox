package dev.screengoated.toolbox.mobile.shared.live

import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GeminiLiveLifecycleAdapterTest {
    @Test
    fun closedBeforeReady1008_isNotRetried() = runTest {
        val opened = mutableListOf<RejectingSession>()
        val adapter = adapter(closeCode = 1008, opened = opened)

        assertNull(adapter.ensureReady())

        assertEquals(GeminiLiveLifecyclePhase.FAILED, adapter.state.phase)
        assertEquals(1, opened.size)
        assertTrue("the rejected socket is closed", opened.single().closed)
    }

    @Test
    fun closedBeforeReady1007_isNotRetried() = runTest {
        val adapter = adapter(closeCode = 1007, opened = mutableListOf())
        adapter.ensureReady()
        assertEquals(GeminiLiveLifecyclePhase.FAILED, adapter.state.phase)
        assertEquals(FailureKind.INVALID_KEY, adapter.lastFailure?.kind)
    }

    @Test
    fun quotaCloseDuringSetup_failsWithTheQuotaCause() = runTest {
        val opened = mutableListOf<RejectingSession>()
        val adapter = adapter(closeCode = 1011, opened = opened, reason = QUOTA_REASON)
        assertNull(adapter.ensureReady())
        assertEquals(GeminiLiveLifecyclePhase.FAILED, adapter.state.phase)
        assertEquals(1, opened.size)
        assertEquals(FailureKind.QUOTA_EXHAUSTED, adapter.lastFailure?.kind)
        assertEquals("Gemini quota reached", adapter.lastFailure?.text("en")?.first)
    }

    @Test
    fun closedBeforeReadyServerRestart_backsOffForReconnect() = runTest {
        val adapter = adapter(closeCode = 1011, opened = mutableListOf(), reason = "Internal error encountered.")
        adapter.ensureReady()
        assertEquals(GeminiLiveLifecyclePhase.BACKING_OFF, adapter.state.phase)
        assertEquals(FailureKind.PROVIDER_OUTAGE, adapter.lastFailure?.kind)
    }

    @Test
    fun closeClassificationFollowsTheSharedFailureRule() {
        val final = listOf(
            1002 to "protocol error", 1003 to "unexpected binary frame",
            1007 to "Request contains an invalid argument.", 1008 to "policy violation", 1009 to "message too big",
            1011 to QUOTA_REASON, 1008 to "API key expired. Please renew the API key.",
            1008 to "models/x is not supported for bidiGenerateContent",
        )
        for ((code, reason) in final) {
            assertFalse("$code $reason", requireNotNull(GeminiLiveReport.close(code, reason)).isTransient)
        }
        val transient = listOf(1000 to "", 1001 to "going away", 1006 to "", 1011 to "Internal error encountered.", 1013 to "")
        for ((code, reason) in transient) {
            assertTrue("$code $reason", requireNotNull(GeminiLiveReport.close(code, reason)).isTransient)
        }
        assertTrue(GeminiLiveSessionFailure.ClosedBeforeReady(null, null).isTransient())
    }

    private fun adapter(
        closeCode: Int,
        opened: MutableList<RejectingSession>,
        reason: String = "API key expired. Please renew the API key.",
    ) = GeminiLiveLifecycleAdapter(
        policy = GeminiLiveLifecyclePolicy.continuous(),
        clockMs = { 1_000L },
        openConnectedSession = { RejectingSession(closeCode, reason).also { opened += it } },
        setupPayload = { "{}" },
    )

    private class RejectingSession(
        private val closeCode: Int,
        private val reason: String,
    ) : GeminiLiveConnectedSession {
        var closed = false
        override val phase: GeminiLiveSessionPhase = GeminiLiveSessionPhase.AWAITING_SETUP

        override suspend fun activate(
            setupPayload: String,
            timeoutMs: Long,
            dispatchSetup: ((() -> Boolean) -> Boolean)?,
        ): GeminiLiveReadySession = throw GeminiLiveSessionException(
            GeminiLiveSessionFailure.ClosedBeforeReady(closeCode, reason),
        )

        override fun close() {
            closed = true
        }
    }

    private companion object {
        const val QUOTA_REASON = "You exceeded your current quota, please check your plan and billing details."
    }
}
