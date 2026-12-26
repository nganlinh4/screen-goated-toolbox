package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidHostBatchRegressionTest {

    @Test
    fun batchPassEnvelopeDecoderDistinguishesAllVerdictsAndKeepsErrorsUnchecked() {
        assertEquals(
            BatchPassCheckOutcome.Ok,
            decodeBatchPassCheckEnvelope("""{"ok":true,"result":{"kind":"ok"}}""".toByteArray()),
        )
        assertEquals(
            BatchPassCheckOutcome.Problem("error shown"),
            decodeBatchPassCheckEnvelope(
                """{"ok":true,"result":{"kind":"problem","reason":"error shown"}}""".toByteArray(),
            ),
        )
        assertEquals(
            BatchPassCheckOutcome.Stopped("user_spoke"),
            decodeBatchPassCheckEnvelope(
                """{"ok":true,"result":{"kind":"stopped","reason":"user_spoke"}}""".toByteArray(),
            ),
        )
        assertEquals(
            BatchPassCheckOutcome.Unchecked("timeout"),
            decodeBatchPassCheckEnvelope(
                """{"ok":true,"result":{"kind":"unchecked","reason":"timeout"}}""".toByteArray(),
            ),
        )
        assertTrue(decodeBatchPassCheckEnvelope(null) is BatchPassCheckOutcome.Unchecked)
        assertTrue(decodeBatchPassCheckEnvelope("{bad".toByteArray()) is BatchPassCheckOutcome.Unchecked)
        assertTrue(
            decodeBatchPassCheckEnvelope(
                JniControlCoreBridge().checkBatchPass(0L, "{}".toByteArray()),
            ) is BatchPassCheckOutcome.Unchecked,
        )
    }

    @Test
    fun failedAfterEachPostconditionStopsAfterPassOneWithZeroEffectsOnRemainingRows() {
        val eyesPlatform = DynamicGlanceEyesPlatform()
        val obs = sampleObs(listOf(sampleField(id = 10, pkg = "com.example.app")))
        val platform = FakeHandsPlatform(observation = obs)
        platform.onTypeText = { _, _, _ ->
            eyesPlatform.toggleFrame()
            ActionOutcome(true, "ok")
        }
        val hands = AndroidHostHands(
            eyes = AndroidHostEyes(eyesPlatform),
            platform = platform,
            checkBatchPass = { BatchPassCheckOutcome.Problem("refusal banner appeared") },
        )

        val ans = hands.handleCall("hands.execute", rowsBatchReq(listOf("r1" to "alpha", "r2" to "beta", "r3" to "gamma")))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", ans["status"]!!.jsonPrimitive.content)
        assertEquals("batch_pass_failed", ans["problem"]!!.jsonPrimitive.content)
        assertEquals("refusal banner appeared", ans["because"]!!.jsonPrimitive.content)
        assertEquals(1, platform.typedCalls.size)
        assertEquals("alpha", platform.typedCalls.single().first)
    }

    @Test
    fun uncheckedJudgeVerdictIsExplicitlyAccountedForInReport() {
        val eyesPlatform = DynamicGlanceEyesPlatform()
        val obs = sampleObs(listOf(sampleField(id = 10, pkg = "com.example.app")))
        val platform = FakeHandsPlatform(observation = obs)
        platform.onTypeText = { _, _, _ ->
            eyesPlatform.toggleFrame()
            ActionOutcome(true, "ok")
        }
        val hands = AndroidHostHands(
            eyes = AndroidHostEyes(eyesPlatform),
            platform = platform,
            checkBatchPass = { BatchPassCheckOutcome.Unchecked("judge unavailable") },
        )

        val ans = hands.handleCall("hands.execute", rowsBatchReq(listOf("r1" to "alpha", "r2" to "beta")))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("done", ans["status"]!!.jsonPrimitive.content)
        assertEquals(2, ans["finished_passes"]!!.jsonPrimitive.int)
        assertEquals(2, ans["unchecked_passes"]!!.jsonPrimitive.int)
        val notes = ans["notes"]!!.jsonArray.joinToString("\n") { it.jsonPrimitive.content }
        assertTrue(notes.contains("unchecked"))
        assertEquals(2, platform.typedCalls.size)
    }

    @Test
    fun twoConsecutivePassesWithNoVisibleChangeEndBatchHonestly() {
        val eyesPlatform = DynamicGlanceEyesPlatform() // Never toggled -> identical glance bytes.
        val obs = sampleObs(listOf(sampleField(id = 10, pkg = "com.example.app")))
        val platform = FakeHandsPlatform(observation = obs)
        val hands = AndroidHostHands(
            eyes = AndroidHostEyes(eyesPlatform),
            platform = platform,
            checkBatchPass = { BatchPassCheckOutcome.Ok },
        )

        val ans = hands.handleCall("hands.execute", rowsBatchReq(listOf("r1" to "a", "r2" to "b", "r3" to "c")))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", ans["status"]!!.jsonPrimitive.content)
        assertEquals("no_visible_change", ans["problem"]!!.jsonPrimitive.content)
        assertEquals(2, platform.typedCalls.size)
    }

    @Test
    fun everyBatchSkipsAlreadyActedItemsAfterReorderAndRecycle() {
        val eyesPlatform = DynamicGlanceEyesPlatform()
        val itemA = sampleBtn(id = 1, label = "Act", viewId = "m1", pkg = "com.example.app", top = 10)
        val itemB = sampleBtn(id = 2, label = "Act", viewId = "m2", pkg = "com.example.app", top = 120)
        // Use distinct owner labels via stateDescription? No, in AndroidHostEyes owner=packageName.
        // Recycle changes node IDs and marks while distinct owners live in AndroidBatchLedger unit test below.
        val reorderedA = itemA.copy(id = 11, viewId = "m1", bounds = TargetBounds(10, 120, 200, 200))
        val reorderedB = itemB.copy(id = 12, viewId = "m2", bounds = TargetBounds(10, 10, 200, 90))
        var obs = sampleObs(listOf(itemA, itemB))
        val platform = FakeHandsPlatform(observation = obs, onScroll = { _, _ -> false })
        val actedMarks = mutableListOf<String>()
        platform.setActNodeHandler { nodeId, _ ->
            val hit = platform.observation!!.elements.first { it.id == nodeId }
            actedMarks += hit.viewId!!
            eyesPlatform.toggleFrame()
            obs = sampleObs(listOf(reorderedB, reorderedA))
            platform.observation = obs
            ActionOutcome(true, "ok", verified = true)
        }
        val hands = AndroidHostHands(
            eyes = AndroidHostEyes(eyesPlatform),
            platform = platform,
            checkBatchPass = { BatchPassCheckOutcome.Ok },
        )

        val ans = hands.handleCall("hands.execute", everyBatchReq(name = "Act", kind = "button", afterEach = "updated"))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("done", ans["status"]!!.jsonPrimitive.content)
        assertEquals(2, ans["finished_passes"]!!.jsonPrimitive.int)
        assertEquals(listOf("m1", "m2"), actedMarks)

        // Ledger directly verifies recycled list items with new marks skip already-acted owners.
        val ledger = AndroidBatchLedger()
        val firstView = listOf(
            summary(id = 1, name = "Act", owner = "Row Alpha", mark = "m1"),
            summary(id = 2, name = "Act", owner = "Row Beta", mark = "m2"),
        )
        val firstPick = (ledger.turn(firstView) as BatchLedgerTurn.Next).remaining.first()
        assertEquals("Row Alpha", firstPick.owner)
        ledger.begin(firstPick, firstView)

        val recycledView = listOf(
            summary(id = 22, name = "Act", owner = "Row Beta", mark = "m20"),
            summary(id = 21, name = "Act", owner = "Row Alpha", mark = "m10"),
        )
        val secondPick = (ledger.turn(recycledView) as BatchLedgerTurn.Next).remaining.first()
        assertEquals("Row Beta", secondPick.owner)
        ledger.begin(secondPick, recycledView)
        assertEquals(BatchLedgerTurn.NoneLeft, ledger.turn(recycledView))
    }

    @Test
    fun everyBatchStopsHonestlyOnAmbiguousDuplicateIdentities() {
        val eyesPlatform = DynamicGlanceEyesPlatform()
        val dup1 = sampleBtn(id = 1, label = "Act", viewId = "shared_btn", pkg = "com.example.app", top = 10)
        val dup2 = sampleBtn(id = 2, label = "Act", viewId = "shared_btn", pkg = "com.example.app", top = 120)
        val platform = FakeHandsPlatform(observation = sampleObs(listOf(dup1, dup2)))
        val hands = AndroidHostHands(
            eyes = AndroidHostEyes(eyesPlatform),
            platform = platform,
            checkBatchPass = { BatchPassCheckOutcome.Ok },
        )

        val ans = hands.handleCall("hands.execute", everyBatchReq(name = "Act", kind = "button", afterEach = "updated"))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", ans["status"]!!.jsonPrimitive.content)
        assertEquals("batch_identity_ambiguous", ans["problem"]!!.jsonPrimitive.content)
        assertTrue(platform.clickedNodes.isEmpty())

        // Recycled identical owner+name entries after initial unique marks also turn Unclear.
        val ledger = AndroidBatchLedger()
        val view1 = listOf(
            summary(id = 1, name = "Act", owner = "Same", mark = "m1"),
            summary(id = 2, name = "Act", owner = "Same", mark = "m2"),
        )
        val first = (ledger.turn(view1) as BatchLedgerTurn.Next).remaining.first()
        ledger.begin(first, view1)
        val view2 = listOf(
            summary(id = 21, name = "Act", owner = "Same", mark = "m21"),
            summary(id = 22, name = "Act", owner = "Same", mark = "m22"),
        )
        assertEquals(BatchLedgerTurn.Unclear, ledger.turn(view2))
    }

    @Test
    fun everyBatchOnUnchangedSingleValidItemRunsOnceAndStopsCleanly() {
        val eyesPlatform = DynamicGlanceEyesPlatform()
        val single = sampleBtn(id = 7, label = "Solo", viewId = "solo_1", pkg = "com.example.app", top = 10)
        val platform = FakeHandsPlatform(observation = sampleObs(listOf(single)), onScroll = { _, _ -> false })
        val hands = AndroidHostHands(
            eyes = AndroidHostEyes(eyesPlatform),
            platform = platform,
            checkBatchPass = { BatchPassCheckOutcome.Ok },
        )

        val ans = hands.handleCall("hands.execute", everyBatchReq(name = "Solo", kind = "button", afterEach = "done"))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("done", ans["status"]!!.jsonPrimitive.content)
        assertEquals(1, ans["finished_passes"]!!.jsonPrimitive.int)
        assertEquals(listOf(7), platform.clickedNodes)
    }

    private class DynamicGlanceEyesPlatform : EyesPlatform {
        private var frame = 0
        fun toggleFrame() {
            frame += 1
        }
        override fun activeScreen(): CoreScreen = CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1)
        override suspend fun observeAccessibility(): AccessibilityObservation? = null
        override suspend fun captureCleanFrame(): EyesCapturedFrame {
            val fill = if (frame % 2 == 0) 0.toByte() else 120.toByte()
            val glance = ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { fill }
            return EyesCapturedFrame(activeScreen(), byteArrayOf(1, 2, frame.toByte()), glance, visualRevision = frame.toLong() + 1L)
        }
        override suspend fun cropFrame(screen: CoreScreen, boxNorm: DoubleArray): ByteArray? = null
        override suspend fun readCdpPage(): CdpPageSnapshot? = null
        override suspend fun cdpTabs(): List<CoreTabSummary> = emptyList()
        override suspend fun groundTarget(name: String, context: String): GroundedHit? = null
        override fun mediaSummary(): String? = null
    }

    private fun rowsBatchReq(rows: List<Pair<String, String>>) = buildJsonObject {
        put("call", "b-rows"); put("tool", "batch"); put("goal", "Update rows"); put("include_view", false)
        put("work", buildJsonObject {
            put("kind", "batch")
            put("batch", buildJsonObject {
                put("after_each", "row updated")
                put("passes", buildJsonObject {
                    put("kind", "rows")
                    put("passes", buildJsonArray {
                        rows.forEach { (label, text) ->
                            add(buildJsonObject {
                                put("label", label)
                                put("steps", buildJsonArray {
                                    add(buildJsonObject {
                                        put("action", buildJsonObject { put("kind", "type"); put("text", text); put("replace", false) })
                                        put("target", JsonObject(emptyMap()))
                                        put("optional", false)
                                    })
                                })
                            })
                        }
                    })
                })
            })
        })
    }

    private fun everyBatchReq(name: String, kind: String, afterEach: String) = buildJsonObject {
        put("call", "b-every"); put("tool", "batch"); put("goal", "Act on items"); put("include_view", false)
        put("work", buildJsonObject {
            put("kind", "batch")
            put("batch", buildJsonObject {
                put("after_each", afterEach)
                put("passes", buildJsonObject {
                    put("kind", "every")
                    put("name", name)
                    put("control_kind", kind)
                    put("steps", buildJsonArray {
                        add(buildJsonObject {
                            put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                            put("target", buildJsonObject { put("name", "{it}") })
                            put("optional", false)
                        })
                    })
                })
            })
        })
    }

    private fun summary(id: Int, name: String, owner: String?, mark: String?) = CoreControlSummary(
        id = id,
        kind = "button",
        name = name,
        area = CoreArea(10, id * 20, 100, 40),
        owner = owner,
        mark = mark,
        x = 60,
        y = id * 20 + 20,
    )

    private fun sampleObs(elements: List<AccessibilityElement>) = AccessibilityObservation(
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
                title = "List",
                packageName = "com.example.app",
                active = true,
                focused = true,
                bounds = TargetBounds(0, 0, 1080, 2400),
            ),
        ),
        elements = elements,
        truncated = false,
    )

    private fun sampleBtn(id: Int, label: String, viewId: String, pkg: String, top: Int) = AccessibilityElement(
        id = id,
        role = "button",
        label = label,
        value = null,
        hint = null,
        stateDescription = null,
        viewId = viewId,
        packageName = pkg,
        className = "android.widget.Button",
        bounds = TargetBounds(10, top, 200, top + 80),
        actions = setOf("click"),
        enabled = true,
        visible = true,
        focused = false,
        selected = false,
        checked = null,
        isProtected = false,
        controllerOwned = false,
        target = PhoneControlTargetIdentity(1L, 0, 1L, pkg, "1:$id", TargetBounds(10, top, 200, top + 80), 100L),
    )

    private fun sampleField(id: Int, pkg: String) = AccessibilityElement(
        id = id,
        role = "text_field",
        label = "Input",
        value = null,
        hint = null,
        stateDescription = null,
        viewId = "$pkg:id/input",
        packageName = pkg,
        className = "android.widget.EditText",
        bounds = TargetBounds(10, 10, 300, 100),
        actions = setOf("click", "fill"),
        enabled = true,
        visible = true,
        focused = true,
        selected = false,
        checked = null,
        isProtected = false,
        controllerOwned = false,
        target = PhoneControlTargetIdentity(1L, 0, 1L, pkg, "1:$id", TargetBounds(10, 10, 300, 100), 100L),
    )
}
