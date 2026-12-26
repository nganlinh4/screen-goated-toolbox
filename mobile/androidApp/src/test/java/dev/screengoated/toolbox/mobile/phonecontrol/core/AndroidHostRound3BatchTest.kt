package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Round 3 TDD regression tests for Finding #8: fresh per-pass screen binding with
 * `hands.note_shown`, stale detection on external changes and model-supplied raw
 * coordinates, multi-page empty-gap traversal, verified end vs scroll failure/limit.
 */
class AndroidHostRound3BatchTest {

    @Test
    fun everyBatchWithNoteShownAndBroadPassOneChangeCompletesBothPasses() {
        val frame = AtomicInteger(0)
        val item1 = itemBtn(id = 1, label = "Act", mark = "m1", top = 100)
        val item2 = itemBtn(id = 2, label = "Act", mark = "m2", top = 300)
        val eyesPlatform = DynamicFrameEyes { frame.get() }
        val platform = BatchProbePlatform(sampleObs(PKG, "List", listOf(item1, item2), gen = 1L))
        platform.actNodeHandler = { _, _ ->
            frame.incrementAndGet()
            ActionOutcome(true, "ok", verified = true)
        }
        val eyes = AndroidHostEyes(eyesPlatform)
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 1L, call = "b-shown", tool = "batch", work = everyClickWork("Act"))
        assertEquals("done", ans.coreStatus())
        assertEquals(2, ans["finished_passes"]!!.jsonPrimitive.int)
        assertEquals(listOf(1, 2), platform.clickedNodes)
    }

    @Test
    fun everyBatchExternalChangeAfterBindingIsCaughtAsStale() {
        val frame = AtomicInteger(0)
        val item1 = itemBtn(id = 1, label = "Act", mark = "m1", top = 100)
        val item2 = itemBtn(id = 2, label = "Act", mark = "m2", top = 300)
        val eyesPlatform = DynamicFrameEyes { frame.get() }
        val platform = BatchProbePlatform(sampleObs(PKG, "List", listOf(item1, item2), gen = 1L))
        platform.actNodeHandler = { _, _ ->
            frame.incrementAndGet()
            ActionOutcome(true, "ok", verified = true)
        }
        val eyes = AndroidHostEyes(eyesPlatform)
        val hands = AndroidHostHands(
            eyes = eyes,
            platform = platform,
            onBatchProgress = { update ->
                if (update.stringField("progress") == "2") {
                    // External screen change strictly after pass 2 bound {it}.
                    frame.incrementAndGet()
                }
            },
        )
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 2L, call = "b-ext-stale", tool = "batch", work = everyClickWork("Act"))
        assertEquals("problem", ans.coreStatus())
        assertEquals("stale_target", ans["code"]!!.jsonPrimitive.content)
        assertEquals(listOf(1), platform.clickedNodes)
        assertEquals(0, platform.tapCalls.size)
    }

    @Test
    fun batchModelRawCoordinatesKeepPreBatchStalenessCheck() {
        val frame = AtomicInteger(0)
        val eyesPlatform = DynamicFrameEyes { frame.get() }
        val platform = BatchProbePlatform(sampleObs(PKG, "Canvas", emptyList(), gen = 1L))
        val eyes = AndroidHostEyes(eyesPlatform)
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)
        // Broad screen change after hands.note_shown before raw coordinate step executes.
        frame.incrementAndGet()

        val rawRowsWork = buildJsonObject {
            put("kind", "batch")
            put("batch", buildJsonObject {
                put("passes", buildJsonObject {
                    put("kind", "rows")
                    put("passes", buildJsonArray {
                        add(buildJsonObject {
                            put("label", "row 1")
                            put("steps", buildJsonArray {
                                add(planStep(
                                    buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
                                    buildJsonObject {
                                        put("point", buildJsonArray { add(500); add(500) })
                                    },
                                ))
                            })
                        })
                    })
                })
            })
        }
        val ans = executeHands(hands, gen = 3L, call = "b-raw-stale", tool = "batch", work = rawRowsWork)
        assertEquals("problem", ans.coreStatus())
        assertEquals("stale_target", ans["code"]!!.jsonPrimitive.content)
        assertEquals(0, platform.tapCalls.size)
    }

    @Test
    fun everyBatchTraversesMultipleMovingEmptyScreensBeforeFindingMore() {
        val frame = AtomicInteger(0)
        val pageIndex = AtomicInteger(0)
        val pages = listOf(
            listOf(
                itemBtn(id = 1, label = "Act", mark = "m1", top = 100),
                itemBtn(id = 2, label = "Act", mark = "m2", top = 260),
            ),
            emptyList(),
            emptyList(),
            listOf(itemBtn(id = 3, label = "Act", mark = "m3", top = 100)),
        )
        val eyesPlatform = DynamicFrameEyes { frame.get() }
        val platform = BatchProbePlatform(sampleObs(PKG, "Feed", pages[0], gen = 1L))
        platform.actNodeHandler = { _, _ ->
            frame.incrementAndGet()
            ActionOutcome(true, "ok", verified = true)
        }
        platform.swipeHandler = {
            val next = pageIndex.incrementAndGet()
            if (next < pages.size) {
                frame.incrementAndGet()
                platform.observation = sampleObs(PKG, "Feed", pages[next], gen = next + 1L)
            }
            ActionOutcome(true, "ok")
        }
        val eyes = AndroidHostEyes(eyesPlatform)
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 4L, call = "b-gap", tool = "batch", work = everyClickWork("Act"))
        assertEquals("done", ans.coreStatus())
        assertEquals(3, ans["finished_passes"]!!.jsonPrimitive.int)
        assertEquals(listOf(1, 2, 3), platform.clickedNodes)
    }

    @Test
    fun everyBatchTrueEndAfterSuccessfulScrollReportsVerifiedExhaustion() {
        val frame = AtomicInteger(0)
        val item1 = itemBtn(id = 1, label = "Act", mark = "m1", top = 100)
        val eyesPlatform = DynamicFrameEyes { frame.get() }
        val platform = BatchProbePlatform(sampleObs(PKG, "List", listOf(item1), gen = 1L))
        platform.swipeHandler = { ActionOutcome(true, "ok") }
        val eyes = AndroidHostEyes(eyesPlatform)
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 5L, call = "b-end", tool = "batch", work = everyClickWork("Act"))
        assertEquals("done", ans.coreStatus())
        assertEquals(1, ans["finished_passes"]!!.jsonPrimitive.int)
        assertTrue(ans.stringField("ended").orEmpty().contains("none is left"))
    }

    @Test
    fun everyBatchScrollFailureReportsIncompleteTraversalNotDone() {
        val frame = AtomicInteger(0)
        val item1 = itemBtn(id = 1, label = "Act", mark = "m1", top = 100)
        val eyesPlatform = DynamicFrameEyes { frame.get() }
        val platform = BatchProbePlatform(sampleObs(PKG, "List", listOf(item1), gen = 1L))
        platform.swipeHandler = { ActionOutcome(false, "scroll_failed", "swipe rejected") }
        val eyes = AndroidHostEyes(eyesPlatform)
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 6L, call = "b-scroll-fail", tool = "batch", work = everyClickWork("Act"))
        assertEquals("problem", ans.coreStatus())
        assertEquals("scroll_failed", ans["code"]!!.jsonPrimitive.content)
        assertEquals(1, ans["finished_passes"]!!.jsonPrimitive.int)
        assertEquals(null, ans.stringField("ended"))
    }

    @Test
    fun everyBatchMovingEmptyScreensHittingCapReportsIncompleteTraversal() {
        val frame = AtomicInteger(0)
        val item1 = itemBtn(id = 1, label = "Act", mark = "m1", top = 100)
        val eyesPlatform = DynamicFrameEyes { frame.get() }
        val platform = BatchProbePlatform(sampleObs(PKG, "Infinite", listOf(item1), gen = 1L))
        platform.swipeHandler = {
            val next = frame.incrementAndGet()
            platform.observation = sampleObs(PKG, "Infinite", emptyList(), gen = next + 1L)
            ActionOutcome(true, "ok")
        }
        val eyes = AndroidHostEyes(eyesPlatform)
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 7L, call = "b-scroll-cap", tool = "batch", work = everyClickWork("Act"))
        assertEquals("problem", ans.coreStatus())
        assertEquals("batch_scroll_limit", ans["code"]!!.jsonPrimitive.content)
        assertEquals(1, ans["finished_passes"]!!.jsonPrimitive.int)
        assertEquals(null, ans.stringField("ended"))
    }

    @Test
    fun everyBatchRawCoordinateStepKeepsPreBatchStalenessWhileItUsesFreshPass() {
        val frame = AtomicInteger(0)
        val item1 = itemBtn(id = 1, label = "Act", mark = "m1", top = 100)
        val item2 = itemBtn(id = 2, label = "Act", mark = "m2", top = 300)
        val eyesPlatform = DynamicFrameEyes { frame.get() }
        val platform = BatchProbePlatform(sampleObs(PKG, "List", listOf(item1, item2), gen = 1L))
        platform.tapHandler = {
            // Pass 1's raw coordinate tap changes the screen broadly before pass 2 runs.
            frame.incrementAndGet()
            ActionOutcome(true, "ok")
        }
        val eyes = AndroidHostEyes(eyesPlatform)
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val mixedWork = buildJsonObject {
            put("kind", "batch")
            put("batch", buildJsonObject {
                put("passes", buildJsonObject {
                    put("kind", "every")
                    put("name", "Act")
                    put("control_kind", "button")
                    put("steps", buildJsonArray {
                        add(planStep(
                            buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
                            buildJsonObject { put("name", "{it}") },
                        ))
                        add(planStep(
                            buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
                            buildJsonObject { put("point", buildJsonArray { add(500); add(500) }) },
                        ))
                    })
                })
            })
        }
        val ans = executeHands(hands, gen = 8L, call = "b-mixed-raw", tool = "batch", work = mixedWork)
        assertEquals("problem", ans.coreStatus())
        assertEquals("stale_target", ans["code"]!!.jsonPrimitive.content)
        // Pass 1 succeeded (item 1 + raw tap). Pass 2's {it} (item 2) used fresh pass view and succeeded,
        // while pass 2's raw coordinate step kept the pre-batch note_shown view and stopped as stale_target.
        assertEquals(1, ans["finished_passes"]!!.jsonPrimitive.int)
        assertEquals(listOf(1, 2), platform.clickedNodes)
        assertEquals(1, platform.tapCalls.size)
    }

    private fun everyClickWork(name: String): JsonObject = buildJsonObject {
        put("kind", "batch")
        put("batch", buildJsonObject {
            put("passes", buildJsonObject {
                put("kind", "every")
                put("name", name)
                put("control_kind", "button")
                put("steps", buildJsonArray {
                    add(planStep(
                        buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
                        buildJsonObject { put("name", "{it}") },
                    ))
                })
            })
        })
    }

    private fun itemBtn(id: Int, label: String, mark: String, top: Int): AccessibilityElement {
        val bounds = TargetBounds(20, top, 240, top + 80)
        return AccessibilityElement(
            id = id, role = "button", label = label, value = null, hint = null, stateDescription = null,
            viewId = mark, packageName = PKG, className = "android.widget.Button",
            bounds = bounds, actions = setOf("click"), enabled = true, visible = true, focused = false,
            selected = false, checked = null, isProtected = false, controllerOwned = false,
            target = PhoneControlTargetIdentity(1L, 0, 1L, PKG, "1:$mark", bounds, 100L),
        )
    }

    private class DynamicFrameEyes(private val frameProvider: () -> Int) : EyesPlatform {
        override fun activeScreen(): CoreScreen = CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1)
        override suspend fun observeAccessibility(): AccessibilityObservation? = null
        override suspend fun captureCleanFrame(): EyesCapturedFrame {
            val f = frameProvider()
            val fill = ((f * 97) % 250).toByte()
            val glance = ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { fill }
            return EyesCapturedFrame(activeScreen(), byteArrayOf(1, 2, f.toByte()), glance, visualRevision = f.toLong() + 1L)
        }
        override suspend fun cropFrame(screen: CoreScreen, boxNorm: DoubleArray): ByteArray? = null
        override suspend fun readCdpPage(): CdpPageSnapshot? = null
        override suspend fun cdpTabs(): List<CoreTabSummary> = emptyList()
        override suspend fun groundTarget(name: String, context: String): GroundedHit? = null
        override fun mediaSummary(): String? = null
    }

    private class BatchProbePlatform(
        var observation: AccessibilityObservation?,
    ) : HandsPlatform by FakeHandsPlatform(observation = observation) {
        val clickedNodes = mutableListOf<Int>()
        val tapCalls = mutableListOf<Pair<Float, Float>>()
        var actNodeHandler: (Int, AccessibilityActionVerb) -> ActionOutcome = { _, _ ->
            ActionOutcome(true, "ok", verified = true)
        }
        var swipeHandler: () -> ActionOutcome = { ActionOutcome(true, "ok") }
        var tapHandler: () -> ActionOutcome = { ActionOutcome(true, "ok") }

        override suspend fun observe(): AccessibilityObservation? = observation

        override suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome {
            clickedNodes += targetId
            return actNodeHandler(targetId, verb)
        }

        override suspend fun tapPoint(
            lease: AccessibilitySurfaceLease,
            x: Float,
            y: Float,
            holdMs: Long?,
            owner: PhoneControlEffectOwner,
            expectedVisualRevision: Long?,
        ): ActionOutcome {
            tapCalls += x to y
            return tapHandler()
        }

        override suspend fun scrollNode(targetId: Int, forward: Boolean): Boolean = false

        override suspend fun swipe(
            lease: AccessibilitySurfaceLease,
            fromX: Float,
            fromY: Float,
            toX: Float,
            toY: Float,
            durationMs: Long,
            owner: PhoneControlEffectOwner,
            expectedVisualRevision: Long?,
        ): ActionOutcome = swipeHandler()
    }

    private companion object {
        const val PKG = "com.example.list"
    }
}
