package dev.screengoated.toolbox.mobile.shared.live

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * Replays `reconnectBudget` from
 * parity-fixtures/gemini-live-session/transcription-send-recovery.json, which
 * Windows replays against `ReconnectBudget` (src/api/audio/live_reconnect.rs).
 */
class GeminiLiveReconnectBudgetTest {
    private val fixture by lazy {
        val path = "parity-fixtures/gemini-live-session/transcription-send-recovery.json"
        val file = generateSequence(File(".").absoluteFile) { it.parentFile }
            .map { File(it, path) }.first(File::isFile)
        Json.parseToJsonElement(file.readText()).jsonObject
    }

    @Test
    fun budgetMatchesTheSharedCases() {
        assertEquals(
            GeminiLiveReconnectBudget.HEALTHY_SESSION_MS,
            fixture.getValue("healthySessionMs").jsonPrimitive.long,
        )
        assertEquals(
            GeminiLiveReconnectBudget.LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS,
            fixture.getValue("maxReconnectAttempts").jsonPrimitive.int,
        )
        val cases = fixture.getValue("reconnectBudget").jsonArray
        assertEquals(5, cases.size)
        for (case in cases) {
            val name = case.jsonObject.getValue("name").jsonPrimitive.content
            val budget = GeminiLiveReconnectBudget(connectedAtMs = 0)
            case.jsonObject.getValue("steps").jsonArray.forEachIndexed { index, element ->
                val step = element.jsonObject
                fun atMs() = step.getValue("atMs").jsonPrimitive.long
                when (val op = step.getValue("op").jsonPrimitive.content) {
                    "nextOpen" -> {
                        val expected = step.getValue("waitMs").takeUnless { it is JsonNull }?.jsonPrimitive?.long
                        assertEquals("$name step $index", expected, budget.nextOpen(atMs()))
                    }
                    "opened" -> budget.opened(atMs())
                    "delivered" -> budget.sessionDelivered()
                    else -> error("$name: unknown op $op")
                }
            }
        }
    }

    @Test
    fun aSpentStreakStaysSpentUntilASessionProvesHealthy() {
        val budget = GeminiLiveReconnectBudget(connectedAtMs = 0, maxOpens = 1)
        assertEquals(0L, budget.nextOpen(10))
        assertNull(budget.nextOpen(10))
        assertNull(budget.nextOpen(1_000_000))
    }
}
