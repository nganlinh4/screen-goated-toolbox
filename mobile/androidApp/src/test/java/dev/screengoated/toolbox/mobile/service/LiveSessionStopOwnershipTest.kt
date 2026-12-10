package dev.screengoated.toolbox.mobile.service

import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Replays `parity-fixtures/live-translate/session-stop-ownership.json`. */
@OptIn(ExperimentalCoroutinesApi::class)
class LiveSessionStopOwnershipTest {
    @Test fun sharedSessionStopOwnershipCases() {
        val cases = fixtureCases()
        assertTrue(cases.isNotEmpty())
        for ((event, expected) in cases) {
            var observed: String? = null
            runTest {
                observed = when (event) {
                    "replacement_during_stop_join" -> replacementDuringStopJoin()
                    "old_cleanup_after_replacement" -> oldCleanupAfterReplacement()
                    "stop_before_delayed_start" -> stopBeforeDelayedStart()
                    "current_session_stops" -> currentSessionStops()
                    // Android Live Translate has no in-overlay model download to cancel.
                    "replacement_during_download_cancel" -> WINDOWS_ONLY
                    else -> error("Unwired session stop ownership case $event")
                }
            }
            if (observed != WINDOWS_ONLY) assertEquals(event, expected, observed)
        }
    }

    private fun TestScope.replacementDuringStopJoin(): String {
        val finishing = CompletableDeferred<Unit>()
        val release = CompletableDeferred<Unit>()
        val original = backgroundScope.launch {
            try { awaitCancellation() } finally {
                withContext(NonCancellable) { finishing.complete(Unit); release.await() }
            }
        }
        runCurrent()
        var current: Job? = original
        val stop = backgroundScope.launch { awaitLiveSessionStop(original, { current === it }) { current = null } }
        runCurrent()
        assertTrue(finishing.isCompleted)
        val replacement = backgroundScope.launch { awaitCancellation() }
        current = replacement
        release.complete(Unit)
        runCurrent()
        assertTrue(stop.isCompleted)
        return if (current === replacement) "replacement_preserved" else "replacement_cleared"
    }

    private suspend fun TestScope.oldCleanupAfterReplacement(): String {
        val owner = LiveSessionEpoch()
        val oldEpoch = owner.advance()
        val original = backgroundScope.launch { awaitCancellation() }
        runCurrent()
        original.cancel()
        owner.advance()
        val replacement = backgroundScope.launch { awaitCancellation() }
        var current: Job? = replacement
        val cleaned = awaitLiveSessionStop(original, { owner.isCurrent(oldEpoch) && current === it }) {
            current = null
        }
        return if (!cleaned && current === replacement) "replacement_preserved" else "replacement_cleared"
    }

    private fun TestScope.stopBeforeDelayedStart(): String {
        val owner = LiveSessionEpoch()
        val starting = owner.advance()
        var starts = 0
        backgroundScope.launch {
            delay(600)
            if (owner.isCurrent(starting)) starts++
        }
        runCurrent()
        owner.advance()
        advanceTimeBy(600)
        runCurrent()
        return if (starts == 0) "no_late_start" else "late_start"
    }

    private suspend fun TestScope.currentSessionStops(): String {
        val original = backgroundScope.launch { awaitCancellation() }
        runCurrent()
        var current: Job? = original
        var finished = false
        val stopped = awaitLiveSessionStop(original, { current === it }) { current = null; finished = true }
        return if (stopped && finished && current == null) "current_retired" else "current_kept"
    }

    private fun fixtureCases(): List<Pair<String, String>> {
        val root = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).absoluteFile) { it.parentFile }
            .first { File(it, FIXTURE_PATH).isFile }
        return Json.parseToJsonElement(File(root, FIXTURE_PATH).readText()).jsonObject
            .getValue("cases").jsonArray.map { raw ->
                val case = raw.jsonObject
                case.getValue("event").jsonPrimitive.content to case.getValue("result").jsonPrimitive.content
            }
    }

    private companion object {
        const val FIXTURE_PATH = "parity-fixtures/live-translate/session-stop-ownership.json"
        const val WINDOWS_ONLY = "windows_only"
    }
}
