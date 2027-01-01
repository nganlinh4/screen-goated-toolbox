package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.service.GeminiLiveSocketClient.LiveSocketEvent
import dev.screengoated.toolbox.mobile.service.PendingLiveAudio
import dev.screengoated.toolbox.mobile.service.offerLiveServerFrame
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed
import dev.screengoated.toolbox.mobile.shared.live.TranscriptionDelivery
import dev.screengoated.toolbox.mobile.shared.live.liveUserFailure
import java.io.File
import java.io.IOException
import java.util.concurrent.LinkedBlockingDeque
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Replays parity-fixtures/gemini-live-session/dictation-reconnect.json, whose
 * canonical replay is Windows `stream_loop/loop_tests/fixture_tests.rs`, on
 * virtual time with scripted sessions. See .claude/parity/gemini-live-session.md.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class GeminiLiveDictationStreamTest {
    @Test
    fun dictationReconnectMatchesTheSharedFixture() {
        val cases = fixture().getValue("cases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        cases.forEach(::replay)
    }

    @Test
    fun postStopTailWaitMatchesSharedWindowsContract() = runTest {
        val tail = fixture().getValue("tailWait").jsonObject
        assertEquals(tail.getValue("initialMs").jsonPrimitive.long, GeminiLiveDictationStream.FINAL_INITIAL_MS)
        assertEquals(tail.getValue("extensionMs").jsonPrimitive.long, GeminiLiveDictationStream.FINAL_EXTENSION_MS)
        assertEquals(tail.getValue("maxMs").jsonPrimitive.long, GeminiLiveDictationStream.FINAL_MAX_MS)
        assertEquals(1_200L, GeminiLiveDictationStream.extendDictationTailDeadline(1_200L, 100L, 5_000L))
        assertEquals(1_700L, GeminiLiveDictationStream.extendDictationTailDeadline(1_200L, 1_000L, 5_000L))
        assertEquals(5_000L, GeminiLiveDictationStream.extendDictationTailDeadline(1_200L, 4_900L, 5_000L))

        val silentLink = ScriptedLink(JsonObject(emptyMap()), ArrayList())
        val stream = GeminiLiveDictationStream(
            dedicated = true,
            transcript = GeminiLiveInputTranscript(true, TranscriptionDelivery(), StringBuilder(), StringBuilder(), {}, {}),
            firstLink = silentLink,
            open = { _, _ -> error("finish must not reopen") },
            nowMs = { testScheduler.currentTime },
        )
        stream.finish()
        assertEquals(GeminiLiveDictationStream.FINAL_INITIAL_MS, testScheduler.currentTime)
    }

    @Test
    fun theStopSendsClosingSilenceAfterTheLastCapturedSound() = runTest {
        val sent = ArrayList<ShortArray>()
        var ended = false
        val link = object : DictationLink {
            override val events = LinkedBlockingDeque<LiveSocketEvent>()
            override fun sendAudio(samples: ShortArray) = sent.add(samples)
            override fun sendAudioStreamEnd() = true.also { ended = true }
            override fun retire() = Unit
        }
        val stream = GeminiLiveDictationStream(
            dedicated = false,
            transcript = GeminiLiveInputTranscript(false, null, StringBuilder(), StringBuilder(), {}, {}),
            firstLink = link,
            open = { _, _ -> error("finish must not reopen") },
            nowMs = { testScheduler.currentTime },
            closingSilence = ShortArray(16_000),
        )
        stream.append(ShortArray(100) { 7 })
        stream.finish()
        assertEquals(List(100) { 7.toShort() } + List(16_000) { 0.toShort() }, sent.flatMap { it.toList() })
        assertTrue(ended)
    }

    private fun replay(case: JsonObject) = runTest {
        val name = case.string("name")
        val expect = case.getValue("expect").jsonObject
        val dedicated = when (case.string("model")) {
            "dedicated" -> true
            "general" -> false
            else -> error("$name: unknown model kind")
        }
        val sessions = case.getValue("sessions").jsonArray.map { it.jsonObject }
        val later = case["laterOpens"]?.jsonObject ?: JsonObject(emptyMap())
        val sent = ArrayList<Short>()
        val links = ArrayList<ScriptedLink>()
        val reopenHandles = ArrayList<String?>()
        fun openScripted(script: JsonObject): ScriptedLink {
            script["openError"]?.let { throw IOException(it.jsonPrimitive.content) }
            return ScriptedLink(script, sent).also(links::add)
        }
        val pending = PendingLiveAudio()
        val transcript = GeminiLiveInputTranscript(dedicated, TranscriptionDelivery(), StringBuilder(), StringBuilder(), {}, {})
        val stream = GeminiLiveDictationStream(
            dedicated = dedicated,
            transcript = transcript,
            firstLink = openScripted(sessions[0]),
            open = { handle, _ ->
                reopenHandles += handle
                openScripted(sessions.getOrNull(reopenHandles.size) ?: later)
            },
            nowMs = { testScheduler.currentTime },
            pending = pending,
        )
        // Like the capture callback: 16 numbered, never silent, samples per ms.
        val captured = ArrayList<Short>()
        var nextSample = 1
        val capture = launch {
            while (true) {
                delay(10)
                val chunk = ShortArray(160) {
                    nextSample.toShort().also { nextSample = if (nextSample == Short.MAX_VALUE.toInt()) 1 else nextSample + 1 }
                }
                captured.addAll(chunk.toList())
                stream.append(chunk)
                links.filterNot(ScriptedLink::retired).forEach(ScriptedLink::nextPoll)
            }
        }
        val stopper = launch {
            delay(case.getValue("runForMs").jsonPrimitive.long)
            stream.stop()
        }
        val failure = stream.run()
        val elapsedMs = testScheduler.currentTime
        capture.cancel()
        stopper.cancel()
        val leftover = pending.take(Int.MAX_VALUE).toList()

        expect["reopenHandles"]?.jsonArray?.let { handles ->
            assertEquals("$name: reopen handles", handles.map { it.jsonPrimitive.contentOrNull }, reopenHandles)
        }
        expect["minReopens"]?.jsonPrimitive?.int?.let { min ->
            assertTrue("$name: ${reopenHandles.size} reopens", reopenHandles.size >= min)
        }
        val kind = expect["failureKind"]?.jsonPrimitive?.content
        val message = expect["failureMessage"]?.jsonPrimitive?.content
        if (kind == null && message == null) {
            assertNull("$name: $failure", failure)
        } else {
            requireNotNull(failure) { "$name: the stream must end early" }
            kind?.let { assertEquals(name, it, liveUserFailure(failure).kind.code) }
            message?.let { assertEquals(name, it, failure.message) }
        }
        if (expect["noAudioLost"]?.jsonPrimitive?.boolean == true) {
            assertEquals("$name: audio was lost, duplicated or reordered", captured, sent + leftover)
        }
        expect["minElapsedMs"]?.jsonPrimitive?.long?.let { min ->
            assertTrue("$name: $elapsedMs ms", elapsedMs >= min)
        }
        expect["committed"]?.jsonPrimitive?.content?.let { committed ->
            assertEquals("$name: committed text", committed, transcript.text)
            // The stop keeps it, whether a session is still open or the stream failed.
            assertEquals("$name: final result", committed, stream.finish())
        }
    }

    /** A session that releases its script one poll round per capture tick, like one Windows loop tick. */
    private class ScriptedLink(script: JsonObject, private val sent: MutableList<Short>) : DictationLink {
        override val events = LinkedBlockingDeque<LiveSocketEvent>()
        private val polls = ArrayDeque<JsonObject?>()
        private var sendsLeft = script["sendsBeforeFailure"]?.jsonPrimitive?.int
        var retired = false
            private set

        init {
            script["events"]?.jsonArray?.map { it.jsonObject }?.forEach { event ->
                val idle = event["idle"]?.jsonPrimitive?.int
                if (idle != null) repeat(idle) { polls.add(null) } else polls.add(event)
            }
            nextPoll()
        }

        /** Delivers events up to the next empty poll, which ends the round. */
        fun nextPoll() {
            while (true) {
                if (polls.isEmpty()) return
                val event = polls.removeFirst() ?: return
                val close = event["close"]?.jsonObject
                if (close != null) {
                    val cause = GeminiLiveClosed.of(close.getValue("code").jsonPrimitive.int, close.string("reason"))
                    events.offer(LiveSocketEvent.Closed(cause))
                } else {
                    offerLiveServerFrame(serverMessage(event), events, CompletableDeferred(Unit))
                }
            }
        }

        override fun sendAudio(samples: ShortArray): Boolean {
            sendsLeft?.let { left ->
                if (left == 0) return false
                sendsLeft = left - 1
            }
            samples.filterTo(sent) { it != 0.toShort() }
            return true
        }

        override fun sendAudioStreamEnd(): Boolean = true

        override fun retire() {
            retired = true
        }

        private fun serverMessage(event: JsonObject): String = buildJsonObject {
            event["final"]?.let { text ->
                put("serverContent", buildJsonObject { put("inputTranscription", buildJsonObject { put("text", text) }) })
            }
            event["resumption"]?.let { handle ->
                put("sessionResumptionUpdate", buildJsonObject {
                    put("newHandle", handle)
                    put("resumable", event["resumable"] ?: JsonPrimitive(true))
                })
            }
            if (event["goAway"]?.jsonPrimitive?.booleanOrNull == true) {
                put("goAway", buildJsonObject { put("timeLeft", "1s") })
            }
        }.toString()
    }

    private fun fixture(): JsonObject {
        val start = File(requireNotNull(System.getProperty("user.dir"))).absoluteFile
        val file = generateSequence(start) { it.parentFile }
            .map { File(it, "parity-fixtures/gemini-live-session/dictation-reconnect.json") }
            .firstOrNull(File::isFile)
            ?: error("Missing dictation-reconnect fixture above $start")
        return Json.parseToJsonElement(file.readText()).jsonObject
    }
}

private fun JsonObject.string(field: String) = getValue(field).jsonPrimitive.content
