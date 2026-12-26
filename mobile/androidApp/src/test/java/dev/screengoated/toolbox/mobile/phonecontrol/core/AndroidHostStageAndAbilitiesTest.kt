package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTargetAuthority
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTextTarget
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.passwordFieldBlocked
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.rejectProtectedTextTarget
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidHostStageAndAbilitiesTest {

    @Test
    fun hoverPointAtEmptyReadAndEmptyBatchReportProblemsHonestly() {
        val el = sampleElement(id = 1, role = "button", label = "Submit", bounds = TargetBounds(10, 10, 110, 60))
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = sampleObservation(emptyList())))
        val platform = FakeHandsPlatform(observation = sampleObservation(listOf(el)))
        val hands = AndroidHostHands(eyes, platform)

        for (action in listOf("hover", "point_at")) {
            val ans = executeSteps(
                hands,
                buildJsonArray {
                    add(buildJsonObject {
                        put("action", buildJsonObject { put("kind", action) })
                        put("target", buildJsonObject { put("id", 1); put("name", "Submit") })
                        put("optional", false)
                    })
                },
            )
            assertEquals("problem", ans["status"]!!.jsonPrimitive.content)
            assertEquals("unsupported_action", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        }

        val emptyRead = executeSteps(
            hands,
            buildJsonArray {
                add(buildJsonObject {
                    put("action", buildJsonObject { put("kind", "read_text") })
                    put("target", JsonObject(emptyMap()))
                    put("optional", false)
                })
            },
        )
        assertEquals("problem", emptyRead["status"]!!.jsonPrimitive.content)
        assertEquals("empty_text", emptyRead["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)

        val missingWords = executeSteps(
            hands,
            buildJsonArray {
                add(buildJsonObject {
                    put("action", buildJsonObject { put("kind", "read_text"); put("words", "nonexistent") })
                    put("target", JsonObject(emptyMap()))
                    put("optional", false)
                })
            },
        )
        assertEquals("words_not_found", missingWords["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)

        val emptyBatch = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "b-empty"); put("tool", "batch")
                put("work", buildJsonObject {
                    put("kind", "batch")
                    put("batch", buildJsonObject {
                        put("passes", buildJsonObject {
                            put("kind", "every")
                            put("name", "Missing Control")
                            put("steps", JsonObject(emptyMap())["x"] ?: buildJsonArray {})
                        })
                    })
                })
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("problem", emptyBatch["status"]!!.jsonPrimitive.content)
        assertEquals("no_matching_controls", emptyBatch["code"]!!.jsonPrimitive.content)
    }

    @Test
    fun movePathPreservesAllPointsDoubleClickIsAtomicAndKeepScrollingRepeatsUntilRetired() {
        val el = sampleElement(id = 2, role = "button", label = "Target", bounds = TargetBounds(100, 200, 300, 400))
        var scrolls = 0
        val obs = sampleObservation(
            listOf(
                el,
                sampleElement(id = 3, role = "scroll_container", actions = setOf("scroll_forward"), bounds = TargetBounds(0, 0, 1080, 2400)),
            ),
        )
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs))
        val platform = FakeHandsPlatform(
            observation = obs,
            onScroll = { _, _ ->
                scrolls += 1
                true
            },
        )
        val hands = AndroidHostHands(eyes, platform)

        // move_path must pass all 3 points, not just start/end.
        val pathAns = executeSteps(
            hands,
            buildJsonArray {
                add(buildJsonObject {
                    put("action", buildJsonObject {
                        put("kind", "move_path")
                        put("duration_ms", 300)
                        put("points", buildJsonArray {
                            add(buildJsonArray { add(100); add(100) })
                            add(buildJsonArray { add(500); add(800) })
                            add(buildJsonArray { add(900); add(200) })
                        })
                    })
                    put("target", JsonObject(emptyMap()))
                    put("optional", false)
                })
            },
        )
        assertEquals("done", pathAns["status"]!!.jsonPrimitive.content)
        assertEquals(1, platform.movedPaths.size)
        assertEquals(3, platform.movedPaths.single().size)

        // double_click uses atomic doubleTapPoint instead of two separate taps.
        val dblAns = executeSteps(
            hands,
            buildJsonArray {
                add(buildJsonObject {
                    put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 2) })
                    put("target", buildJsonObject { put("point", buildJsonArray { add(500); add(500) }) })
                    put("optional", false)
                })
            },
        )
        assertEquals("done", dblAns["status"]!!.jsonPrimitive.content)
        assertEquals(1, platform.doubleTaps.size)
        assertTrue(platform.tapVisualRevisions.isEmpty())

        // keep_scrolling scrolls repeatedly until retired.
        val finished = CountDownLatch(1)
        val scrollRes = CopyOnWriteArrayList<JsonObject>()
        val worker = thread {
            scrollRes += executeSteps(
                hands,
                buildJsonArray {
                    add(buildJsonObject {
                        put("action", buildJsonObject { put("kind", "keep_scrolling"); put("direction", "down"); put("speed", 10) })
                        put("target", JsonObject(emptyMap()))
                        put("optional", false)
                    })
                },
            )
            finished.countDown()
        }
        val waitStart = System.currentTimeMillis()
        while (scrolls < 2 && System.currentTimeMillis() - waitStart < 2_000L) {
            Thread.sleep(10)
        }
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke") })
        assertTrue(finished.await(2, TimeUnit.SECONDS))
        worker.join(1_000)
        assertTrue("keep_scrolling must scroll more than once", scrolls >= 2)
        assertEquals("stopped", scrollRes.single()["status"]!!.jsonPrimitive.content)
    }

    @Test
    fun stageHushDelayAndCancellationAndAllowlistedCoreLogsWork() {
        val captions = CopyOnWriteArrayList<Pair<String?, String?>>()
        val logs = CopyOnWriteArrayList<String>()
        val stage = AndroidHostStage(
            sink = object : StageStateSink {
                override fun onCaption(input: String?, output: String?) { captions += input to output }
                override fun onResult(summary: String?, payload: JsonObject) = Unit
                override fun onJobState(label: String?, active: Boolean) = Unit
                override fun onWatching(watching: Boolean) = Unit
                override fun onClear(ids: List<String>) = Unit
                override fun onSessionEvent(event: JsonObject) = Unit
                override fun onUserNotice(level: String, message: String) = Unit
            },
            logSink = logs::add,
        )
        try {
            stage.handleEvent("stage.show_say", """{"text":"Answer one"}""".toByteArray())
            stage.handleEvent("stage.hush_text", """{"after_ms":120}""".toByteArray())
            Thread.sleep(30)
            assertFalse(captions.any { it.first == "" && it.second == "" })
            // New text cancels the scheduled hush.
            stage.handleEvent("stage.show_say", """{"text":"Answer two"}""".toByteArray())
            Thread.sleep(160)
            assertFalse(captions.any { it.first == "" && it.second == "" })
            // Uncancelled delayed hush eventually fires.
            stage.handleEvent("stage.hush_text", """{"after_ms":60}""".toByteArray())
            Thread.sleep(180)
            assertTrue(captions.any { it.first == "" && it.second == "" })

            // C14: structured allowlisted fields pass through; user text / URLs are stripped.
            stage.handleEvent(
                "runtime.log",
                """{"line":"[Control] event=direct_kind round=2 conf=0.81 resuming=true failures=1 duration_ms=420 status=done tool=act state=working url=https://secret.example text=private_user_words"}""".toByteArray(),
            )
            val emitted = logs.single()
            assertFalse(emitted.contains("secret.example"))
            assertFalse(emitted.contains("private_user_words"))
            val parsed = PhoneControlLog.parseDiagnosticEvent(emitted)
            assertEquals("control_core_log", parsed.name)
            assertEquals("direct_kind", parsed.fields["event"])
            assertEquals(2L, parsed.fields["round"])
            assertEquals(0.81, parsed.fields["conf"] as Double, 1e-9)
            assertEquals(true, parsed.fields["resuming"])
            assertEquals(1L, parsed.fields["failures"])
            assertEquals(420L, parsed.fields["duration_ms"])
            assertEquals("done", parsed.fields["status"])
            assertEquals("act", parsed.fields["tool"])
            assertEquals("working", parsed.fields["state"])
            assertNull(parsed.fields["url"])
            assertNull(parsed.fields["text"])

            assertNull(formatAllowlistedCoreLogLine("free text only with no allowlisted keys"))
        } finally {
            stage.close()
        }
    }

    @Test
    fun pauseSpeechPausesAndResumesWithoutDiscardingQueue() {
        val playback = FakePlaybackSink()
        val orbAudio = AndroidHostOrbAudio(
            playback = playback,
            uiSink = object : OrbAudioUiSink {
                override fun onOrbState(state: String, caption: String?, iconOverride: String?) = Unit
                override fun onSoundLevel(level: Float) = Unit
                override fun onRestoreHome() = Unit
                override fun onSetupNotice(message: String) = Unit
            },
        )
        orbAudio.handleEvent("audio.speak_pcm", byteArrayOf(1, 2, 3, 4))
        orbAudio.handleEvent("audio.pause_speech", """{"paused":true}""".toByteArray())
        orbAudio.handleEvent("audio.pause_speech", """{"paused":false}""".toByteArray())
        assertEquals(0, playback.stops)
        assertEquals(listOf(true, false), playback.pauseCalls)
        assertEquals(1, playback.chunks.size)
        orbAudio.handleEvent("audio.hush_speech", ByteArray(0))
        assertEquals(1, playback.stops)
    }

    @Test
    fun passwordFieldRefusalProducesTypedNonRetryableFailure() = runBlocking {
        val failure = passwordFieldBlocked()
        assertEquals("password_field_blocked", failure.code)
        assertFalse(failure.retryable)
        assertNotNull(failure.message)

        val protectedTarget = AccessibilityTextTarget(
            id = 9,
            identity = PhoneControlTargetIdentity(
                snapshotGeneration = 1L,
                displayId = 0,
                windowId = 1L,
                packageOrSurface = "com.example",
                nodeOrDocumentIdentity = "1:9",
                bounds = TargetBounds(0, 0, 200, 80),
                observationTimestampMs = 100L,
            ),
            authority = AccessibilityTargetAuthority.ROUTINE,
            isProtected = true,
        )
        val result = rejectProtectedTextTarget(protectedTarget)
        assertNotNull(result)
        assertEquals("password_field_blocked", result!!.code)
        assertFalse(result.retryable)
        assertNull(rejectProtectedTextTarget(protectedTarget.copy(isProtected = false)))
    }

    private fun executeSteps(hands: AndroidHostHands, steps: kotlinx.serialization.json.JsonArray): JsonObject =
        hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "st-1"); put("tool", "act"); put("include_view", false)
                put("work", buildJsonObject {
                    put("kind", "steps")
                    put("plan", buildJsonObject { put("steps", steps) })
                })
            },
        ).jsonObject["answer"]!!.jsonObject

    private fun sampleObservation(elements: List<AccessibilityElement>): AccessibilityObservation =
        AccessibilityObservation(
            generation = 1L,
            observedAtMs = 100L,
            displayRotation = 0,
            densityDpi = 420,
            windows = listOf(
                AccessibilityWindowSnapshot(
                    id = 1,
                    displayId = 0,
                    layer = 1,
                    type = "application",
                    title = "Test",
                    packageName = "com.example",
                    active = true,
                    focused = true,
                    bounds = TargetBounds(0, 0, 1080, 2400),
                ),
            ),
            elements = elements,
            truncated = false,
        )

    private fun sampleElement(
        id: Int,
        role: String,
        label: String? = null,
        actions: Set<String> = setOf("click"),
        bounds: TargetBounds,
    ): AccessibilityElement = AccessibilityElement(
        id = id,
        role = role,
        label = label,
        value = null,
        hint = null,
        stateDescription = null,
        viewId = "com.example:id/el_$id",
        packageName = "com.example",
        className = "android.widget.View",
        bounds = bounds,
        actions = actions,
        enabled = true,
        visible = true,
        focused = false,
        selected = false,
        checked = null,
        isProtected = false,
        controllerOwned = false,
        target = PhoneControlTargetIdentity(
            snapshotGeneration = 1L,
            displayId = 0,
            windowId = 1L,
            packageOrSurface = "com.example",
            nodeOrDocumentIdentity = "1:$id",
            bounds = bounds,
            observationTimestampMs = 100L,
        ),
    )
}
