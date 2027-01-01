package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveServerFrame
import dev.screengoated.toolbox.mobile.shared.live.parseGeminiLiveServerFrame
import java.io.File
import java.io.IOException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class GeminiLiveRecordingTest {
    private val frames = Channel<GeminiLiveServerFrame>(Channel.UNLIMITED)
    private val sent = ArrayList<String>()
    private val chunks = ArrayList<String>()

    @Test
    fun `the end of a recording matches the shared cases`() {
        val fixture = Json.parseToJsonElement(fixtureFile().readText()).jsonObject
        val listening = mapOf("turn" to LiveListening.TURN, "continuous" to LiveListening.CONTINUOUS)
        val silence = fixture.getValue("closingSilenceMs").jsonObject.mapValues { it.value.jsonPrimitive.long }
        assertEquals(silence.getValue("continuous"), liveClosingSilence("gemini-4-live-translate").size / 16L)
        assertEquals(silence.getValue("turn"), liveClosingSilence("gemini-3.8-live").size / 16L)
        for (case in fixture.getValue("cases").jsonArray.map { it.jsonObject }) {
            val end = LiveRecordingEnd(
                listening.getValue(case.getValue("endpoint").jsonPrimitive.content),
                case.getValue("audioMs").jsonPrimitive.long,
            )
            for (event in case.getValue("events").jsonArray.map { it.jsonArray }) {
                val atMs = event[0].jsonPrimitive.long
                if (atMs >= end.endsAtMs) break
                val kind = event[1].jsonPrimitive.content
                end.record(progress = kind == "progress", answer = kind == "answer", nowMs = atMs)
            }
            assertEquals(
                case.getValue("name").jsonPrimitive.content,
                case.getValue("expectedEndMs").jsonPrimitive.long,
                end.endsAtMs,
            )
        }
    }

    @Test
    fun `a turn is sent between activity marks and ends with the answer`() = runTest {
        reply(0, """{"setupComplete":{}}""")
        reply(4_000, """{"serverContent":{"inputTranscription":{"text":"Hello"}}}""")
        reply(9_000, """{"serverContent":{"inputTranscription":{"text":" there."}}}""")
        reply(9_300, """{"serverContent":{"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm","data":"AAAA"}}]}}}""")
        reply(9_900, """{"serverContent":{"inputTranscription":{"text":" late"}}}""")

        val text = recording(manualActivity = true).transcribe(ShortArray(4_000), ShortArray(0))

        assertEquals("Hello there.", text)
        assertEquals(listOf("Hello", " there."), chunks)
        assertEquals(9_300L, testScheduler.currentTime)
        assertTrue(sent.first().contains("activityStart") && sent.last().contains("activityEnd"))
        assertEquals("three chunks between two marks", 5, sent.size)
    }

    @Test
    fun `a continuous endpoint ends two seconds after its last report`() = runTest {
        reply(0, """{"setupComplete":{}}""")
        reply(700, """{"serverContent":{"inputTranscription":{"text":"One"}}}""")
        reply(900, """{"serverContent":{"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm","data":"AAAA"}}]}}}""")
        reply(2_000, """{"usageMetadata":{"totalTokenCount":3}}""")
        reply(3_500, """{"serverContent":{"inputTranscription":{"text":" two."}}}""")

        val text = recording(manualActivity = false).transcribe(ShortArray(1_600), ShortArray(3_200))

        assertEquals("One two.", text)
        assertEquals(5_500L, testScheduler.currentTime)
        assertTrue(sent.last().contains("audioStreamEnd"))
        assertEquals("the closing silence follows the recording", 4, sent.size)
    }

    @Test
    fun `the upload waits while too much is queued and times the answer from its end`() = runTest {
        reply(0, """{"setupComplete":{}}""")
        // A slow connection takes everything queued so far after a second.
        val recording = recording(manualActivity = true, queuedBytes = { if (testScheduler.currentTime < 1_000) 2L shl 20 else 0 })

        val text = recording.transcribe(ShortArray(16_000), ShortArray(0))

        assertEquals("", text)
        assertEquals("one second of upload, then the limit for one second of sound", 17_500L, testScheduler.currentTime)
    }

    @Test
    fun `what ends the session is what the caller sees`() = runTest {
        val refusal = GeminiLiveClosed.of(1007, "refused")
        reply(0, """{"setupComplete":{}}""")
        launch { delay(50); frames.close(refusal) }
        val failedSend = runCatching { recording(manualActivity = true, accepts = { false }).transcribe(ShortArray(1_600), ShortArray(0)) }
        assertSame(refusal, failedSend.exceptionOrNull().unwrapped())

        val closedEarly = runCatching { recording(manualActivity = true).transcribe(ShortArray(1_600), ShortArray(0)) }
        assertSame(refusal, closedEarly.exceptionOrNull().unwrapped())
    }

    /** Coroutines may copy an exception to add the caller's stack trace. */
    private fun Throwable?.unwrapped(): Throwable? =
        generateSequence(this) { it.cause }.lastOrNull { it is IOException }

    private fun TestScope.reply(atMs: Long, message: String) {
        val frame = requireNotNull(parseGeminiLiveServerFrame(message))
        if (atMs == 0L) frames.trySend(frame) else launch { delay(atMs); frames.trySend(frame) }
    }

    private fun TestScope.recording(
        manualActivity: Boolean,
        queuedBytes: () -> Long = { 0 },
        accepts: () -> Boolean = { true },
    ) = GeminiLiveRecording(
        manualActivity = manualActivity,
        frames = frames,
        send = { message -> accepts().also { if (it) sent.add(message) } },
        queuedBytes = queuedBytes,
        nowMs = { testScheduler.currentTime },
        onChunk = chunks::add,
    )

    private fun fixtureFile(): File = sequenceOf(File(".."), File("../.."), File("."))
        .map { File(it, "parity-fixtures/preset-system/live-recording-end.json") }
        .first { it.isFile }
}
