package dev.screengoated.toolbox.mobile.service.tts

import dev.screengoated.toolbox.mobile.model.MobileEdgeTtsSettings
import dev.screengoated.toolbox.mobile.model.MobileTtsMethod
import dev.screengoated.toolbox.mobile.model.MobileTtsSpeedPreset
import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveConnectedSession
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveContentPart
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveInlineData
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveReadySession
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveReceiveResult
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveServerFrame
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionPhase
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveWireFormat
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import java.util.concurrent.LinkedBlockingDeque
import java.util.concurrent.atomic.AtomicLong
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Port of Windows `ResponseWatch` (src/api/tts/worker/gemini.rs); see tts-runtime.md. */
class GeminiTtsDeadlineTest {
    /** Replays parity-fixtures/tts-runtime/gemini-response-watch.json. */
    @Test
    fun responseWatchMatchesTheSharedFixture() {
        val fixture = ttsRuntimeFixture("gemini-response-watch.json")
        assertEquals(fixture.long("firstResponseTimeoutMs"), GEMINI_TTS_FIRST_RESPONSE_TIMEOUT_MS)
        assertEquals(fixture.long("idleTimeoutMs"), GEMINI_TTS_RESPONSE_IDLE_TIMEOUT_MS)
        val kind = fixture.getValue("failureKind").jsonPrimitive.content
        for (case in fixture.getValue("cases").jsonArray.map { it.jsonObject }) {
            val name = case.getValue("name").jsonPrimitive.content
            val watch = GeminiTtsResponseWatch(textSentAtMs = 0)
            for (event in case.getValue("events").jsonArray.map { it.jsonObject }) {
                when {
                    "messageAtMs" in event -> watch.messageReceived(event.long("messageAtMs"))
                    "streamEveryMs" in event -> {
                        val every = event.long("streamEveryMs")
                        for (time in every..event.long("untilMs") step every) {
                            assertNull("$name at $time", watch.timedOut(time))
                            watch.messageReceived(time)
                        }
                    }
                    else -> {
                        val time = event.long("checkAtMs")
                        val timeout = watch.timedOut(time)
                        assertEquals("$name at $time", event["timeout"]?.jsonPrimitive?.contentOrNull, timeout?.message)
                        if (timeout != null) {
                            assertEquals(kind, timeout.kind?.code)
                            assertEquals(kind, ttsUserFailure(timeout, MobileTtsMethod.GEMINI_LIVE).kind.code)
                        }
                    }
                }
            }
        }
    }

    private fun JsonObject.long(field: String) = getValue(field).jsonPrimitive.long

    @Test
    fun openSocketThatNeverAnswersFailsAfterTheFirstResponseWait() {
        val clock = AtomicLong(0L)
        val ready = ScriptedReadySession { clock.addAndGet(5_000L); GeminiLiveReceiveResult.TimedOut }
        val sink = LinkedBlockingDeque<ProviderAudioEvent>()

        provider(clock, ready).stream("key", request(), isStale = { false }, sink = sink)

        val failure = sink.single() as ProviderAudioEvent.Error
        assertEquals(FailureKind.TIMEOUT, failure.kind)
        assertEquals(1, ready.closeCount)
        // 20 s at 5 s per silent receive.
        assertEquals(4, ready.receives)
    }

    @Test
    fun responseThatStallsMidwayFailsAfterTheIdleWait() {
        val clock = AtomicLong(0L)
        val ready = ScriptedReadySession { receive ->
            clock.addAndGet(1_000L)
            if (receive <= 3) audioFrame() else GeminiLiveReceiveResult.TimedOut
        }
        val sink = LinkedBlockingDeque<ProviderAudioEvent>()

        provider(clock, ready).stream("key", request(), isStale = { false }, sink = sink)

        val events = sink.toList()
        assertEquals(3, events.count { it is ProviderAudioEvent.PcmData })
        val failure = events.last() as ProviderAudioEvent.Error
        assertTrue(failure.message, failure.message.contains("the rest of the audio"))
        // Last audio at 3 s, so the idle wait ends at 18 s.
        assertEquals(18, ready.receives)
    }

    @Test
    fun longResponseThatKeepsStreamingIsNotCutOff() {
        val clock = AtomicLong(0L)
        val streamedReceives = 400 // 400 s of audio, well past any total cap.
        val ready = ScriptedReadySession { receive ->
            clock.addAndGet(1_000L)
            if (receive < streamedReceives) {
                audioFrame()
            } else {
                GeminiLiveReceiveResult.Frame(GeminiLiveServerFrame(turnComplete = true), GeminiLiveWireFormat.TEXT)
            }
        }
        val sink = LinkedBlockingDeque<ProviderAudioEvent>()

        provider(clock, ready).stream("key", request(), isStale = { false }, sink = sink)

        val events = sink.toList()
        assertEquals(streamedReceives - 1, events.count { it is ProviderAudioEvent.PcmData })
        assertEquals(ProviderAudioEvent.End, events.last())
    }

    private fun provider(clock: AtomicLong, ready: GeminiLiveReadySession) = GeminiTtsProvider(
        openConnectedSession = { AcceptingConnectedSession(ready) },
        detectLanguage = { "eng" },
        elapsedRealtime = clock::get,
        launchBackground = { task -> task() },
        logTiming = {},
    )

    private fun audioFrame() = GeminiLiveReceiveResult.Frame(
        GeminiLiveServerFrame(
            contentParts = listOf(
                GeminiLiveContentPart(text = null, thought = false, inlineData = GeminiLiveInlineData("audio/pcm", "AAAA")),
            ),
        ),
        GeminiLiveWireFormat.TEXT,
    )

    private fun request(): TtsRequest = TtsRequest(
        text = "hello",
        consumer = TtsConsumer.SETTINGS_PREVIEW,
        priority = TtsPriority.PREVIEW,
        requestMode = TtsRequestMode.NORMAL,
        settingsSnapshot = TtsRequestSettingsSnapshot(
            method = MobileTtsMethod.GEMINI_LIVE,
            geminiModel = "test-live-model",
            geminiVoice = "Aoede",
            speedPreset = MobileTtsSpeedPreset.NORMAL,
            languageConditions = emptyList(),
            edgeSettings = MobileEdgeTtsSettings(),
        ),
        ownerToken = "test",
    )

    private class AcceptingConnectedSession(
        private val ready: GeminiLiveReadySession,
    ) : GeminiLiveConnectedSession {
        override val phase: GeminiLiveSessionPhase = GeminiLiveSessionPhase.AWAITING_SETUP

        override suspend fun activate(
            setupPayload: String,
            timeoutMs: Long,
            dispatchSetup: ((() -> Boolean) -> Boolean)?,
        ): GeminiLiveReadySession {
            if (dispatchSetup != null && !dispatchSetup { true }) error("Setup rejected")
            return ready
        }

        override fun close() = Unit
    }

    /** Answers the Nth receive (1-based) with [onReceive]. */
    private class ScriptedReadySession(
        private val onReceive: (Int) -> GeminiLiveReceiveResult,
    ) : GeminiLiveReadySession {
        var closeCount = 0
            private set
        var receives = 0
            private set

        override val phase: GeminiLiveSessionPhase = GeminiLiveSessionPhase.ACTIVE

        override fun trySend(payload: String): Boolean = true

        override suspend fun receive(timeoutMs: Long?): GeminiLiveReceiveResult {
            receives += 1
            return onReceive(receives)
        }

        override fun close() {
            closeCount++
        }
    }
}
