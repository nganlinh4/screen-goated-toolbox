package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlOperationId
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Deterministic regression tests for Wave F3 follow-up review findings #7 and #8
 * using the exact serialized JSON shapes emitted by `native/control_core/src/jni_bridge/protocol.rs`.
 */
class AndroidHostToggleAndWaitRegressionTest {

    // ── Finding #7: Toggle verification ──────────────────────────────────────

    @Test
    fun toggleAlreadyInRequestedStateReturnsDoneWithoutClicking() = runBlocking {
        val sw = toggleEl(id = 1, label = "Sync", checked = true, bounds = TargetBounds(20, 100, 300, 180))
        val obs = observation(listOf(sw))
        val platform = FakeHandsPlatform(observation = obs)
        val actions = newActions(FakeEyesPlatform(observation = obs), platform)

        val onAns = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, id = 1, name = "Sync")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("done", onAns["status"]!!.jsonPrimitive.content)
        assertTrue(onAns["notes"]!!.jsonArray.any { it.jsonPrimitive.content == "already on" })
        assertTrue(platform.clickedNodes.isEmpty())
        assertTrue(platform.tapVisualRevisions.isEmpty())

        val offSw = toggleEl(id = 2, label = "Offline", checked = false, bounds = TargetBounds(20, 220, 300, 300))
        platform.observation = observation(listOf(offSw))
        val offAns = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = false, id = 2, name = "Offline")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("done", offAns["status"]!!.jsonPrimitive.content)
        assertTrue(offAns["notes"]!!.jsonArray.any { it.jsonPrimitive.content == "already off" })
        assertTrue(platform.clickedNodes.isEmpty())
    }

    @Test
    fun toggleDisappearingControlReportsTargetDisappeared() = runBlocking {
        val sw = toggleEl(id = 1, label = "Mode", checked = false, bounds = TargetBounds(20, 100, 300, 180))
        val platform = FakeHandsPlatform(observation = observation(listOf(sw)))
        platform.setActNodeHandler { _, _ ->
            platform.observation = observation(emptyList(), generation = 2L)
            ActionOutcome(true, "ok", verified = true)
        }
        val actions = newActions(FakeEyesPlatform(observation = platform.observation), platform)

        val ans = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, id = 1, name = "Mode")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("problem", ans["status"]!!.jsonPrimitive.content)
        assertEquals("target_disappeared", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
    }

    @Test
    fun toggleMissingPostStateReportsPostconditionUnverified() = runBlocking {
        val before = toggleEl(id = 1, label = "Feature", checked = false, bounds = TargetBounds(20, 100, 300, 180))
        val after = before.copy(checked = null, selected = false, actions = setOf("click"))
        val platform = FakeHandsPlatform(observation = observation(listOf(before)))
        platform.setActNodeHandler { _, _ ->
            platform.observation = observation(listOf(after), generation = 2L)
            ActionOutcome(true, "ok", verified = true)
        }
        val actions = newActions(FakeEyesPlatform(observation = platform.observation), platform)

        val ans = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, id = 1, name = "Feature")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("problem", ans["status"]!!.jsonPrimitive.content)
        assertEquals("postcondition_unverified", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
    }

    @Test
    fun toggleCoordinateOnlyAndUnreadablePreStateRefuseBlindTapsButUniqueContainingControlWorks() = runBlocking {
        val plain = toggleEl(id = 5, label = "Plain", checked = null, actions = setOf("click"), bounds = TargetBounds(100, 100, 400, 200))
        val readable = toggleEl(id = 6, label = "Sync", checked = false, bounds = TargetBounds(400, 1000, 700, 1400))
        val platform = FakeHandsPlatform(observation = observation(listOf(plain)))
        val actions = newActions(FakeEyesPlatform(observation = platform.observation), platform)

        val coordEmpty = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, point = 500.0 to 500.0)) },
            owner = testOwner(),
            context = ActionExecutionContext(preVetAnswered = true, changesState = true),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("toggle_state_unreadable", coordEmpty["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.tapVisualRevisions.isEmpty())
        assertTrue(platform.clickedNodes.isEmpty())

        val unreadable = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, id = 5, name = "Plain")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("toggle_state_unreadable", unreadable["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.clickedNodes.isEmpty())

        platform.observation = observation(listOf(plain, readable))
        platform.setActNodeHandler { nodeId, _ ->
            assertEquals(6, nodeId)
            platform.observation = observation(listOf(plain, readable.copy(checked = true)), generation = 2L)
            ActionOutcome(true, "ok", verified = true)
        }
        val coordHit = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, point = 500.0 to 500.0)) },
            owner = testOwner(),
            context = ActionExecutionContext(preVetAnswered = true, changesState = true),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("done", coordHit["status"]!!.jsonPrimitive.content)
        assertEquals(listOf(6), platform.clickedNodes)
    }

    @Test
    fun toggleReusedViewIdDoesNotReadAnotherRowsStateOrMisidentifyShiftedRow() = runBlocking {
        val sharedViewId = "com.example.app:id/row_switch"
        val rowA = toggleEl(1, null, false, sharedViewId, "1:0.0:$sharedViewId", bounds = TargetBounds(20, 100, 220, 180))
        val rowB = toggleEl(2, null, true, sharedViewId, "1:0.1:$sharedViewId", bounds = TargetBounds(20, 420, 220, 500))
        val platform = FakeHandsPlatform(observation = observation(listOf(rowA, rowB)))
        val actions = newActions(FakeEyesPlatform(observation = platform.observation), platform)

        val stayedOff = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, id = 1, point = 111.0 to 58.0)) },
            owner = testOwner(),
            context = ActionExecutionContext(preVetAnswered = true, changesState = true),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("postcondition_not_verified", stayedOff["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)

        val namedA = rowA.copy(id = 10, label = "Alpha", checked = false, target = rowA.target.copy(nodeOrDocumentIdentity = "1:0.0:$sharedViewId"))
        val namedB = rowB.copy(id = 11, label = "Beta", checked = true, target = rowB.target.copy(nodeOrDocumentIdentity = "1:0.1:$sharedViewId"))
        platform.observation = observation(listOf(namedA, namedB))
        platform.setActNodeHandler { _, _ ->
            platform.observation = observation(
                listOf(namedB.copy(id = 10, bounds = rowA.bounds, target = namedB.target.copy(nodeOrDocumentIdentity = "1:0.0:$sharedViewId"))),
                generation = 2L,
            )
            ActionOutcome(true, "ok", verified = true)
        }
        val vanished = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, id = 10, name = "Alpha")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("target_disappeared", vanished["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)

        platform.observation = observation(listOf(rowA, rowB), generation = 3L)
        platform.setActNodeHandler { nodeId, _ ->
            assertEquals(2, nodeId)
            platform.observation = observation(listOf(rowA, rowB.copy(checked = false)), generation = 4L)
            ActionOutcome(true, "ok", verified = true)
        }
        val rowBOff = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = false, id = 2, point = 111.0 to 192.0)) },
            owner = testOwner(),
            context = ActionExecutionContext(preVetAnswered = true, changesState = true),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("done", rowBOff["status"]!!.jsonPrimitive.content)
        assertTrue(rowBOff["notes"]!!.jsonArray.any { it.jsonPrimitive.content == "turned off" })
    }

    @Test
    fun toggleAmbiguousIdenticalRowsReportsToggleTargetAmbiguous() = runBlocking {
        val sharedViewId = "com.example.app:id/dup_toggle"
        val r1 = toggleEl(1, "Item", false, sharedViewId, "1:a", bounds = TargetBounds(20, 100, 220, 180))
        val r2 = toggleEl(2, "Item", true, sharedViewId, "1:b", bounds = TargetBounds(20, 102, 220, 182))
        val platform = FakeHandsPlatform(observation = observation(listOf(r1)))
        platform.setActNodeHandler { _, _ ->
            platform.observation = observation(
                listOf(r1.copy(id = 3, target = r1.target.copy(nodeOrDocumentIdentity = "1:x")), r2.copy(id = 4, target = r2.target.copy(nodeOrDocumentIdentity = "1:y"))),
                generation = 2L,
            )
            ActionOutcome(true, "ok", verified = true)
        }
        val actions = newActions(FakeEyesPlatform(observation = platform.observation), platform)
        val ans = actions.executeSteps(
            steps = buildJsonArray { add(switchStep(on = true, id = 1, name = "Item")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("toggle_target_ambiguous", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
    }

    // ── Finding #8: Targeted & change-aware waits ────────────────────────────

    @Test
    fun waitForTargetEarlyArrivalRunsDependentStep() = runBlocking {
        val polls = AtomicInteger(0)
        val targetBtn = buttonEl(id = 7, label = "Ready", bounds = TargetBounds(40, 200, 320, 300))
        val platform = object : HandsPlatform by FakeHandsPlatform(observation = observation(emptyList())) {
            val clicks = mutableListOf<Int>()
            override suspend fun observe(): AccessibilityObservation =
                if (polls.incrementAndGet() >= 2) observation(listOf(targetBtn), generation = 2L) else observation(emptyList())
            override suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome {
                clicks += targetId
                return ActionOutcome(true, "ok", verified = true)
            }
        }
        val actions = newActions(FakeEyesPlatform(observation = observation(emptyList())), platform)
        val ans = actions.executeSteps(
            steps = buildJsonArray { add(waitForStep(5, name = "Ready")); add(clickStep(name = "Ready")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("done", ans["status"]!!.jsonPrimitive.content)
        assertEquals(listOf(7), platform.clicks)
    }

    @Test
    fun waitForTargetAbsenceFailsAndPreventsDependentStepsWhileOptionalContinues() = runBlocking {
        val clock = AtomicLong(0L)
        val platform = FakeHandsPlatform(observation = observation(listOf(buttonEl(id = 9, label = "Next"))))
        val actions = newActions(FakeEyesPlatform(observation = observation(emptyList())), platform) { clock.getAndAdd(600L) }

        val requiredAns = actions.executeSteps(
            steps = buildJsonArray { add(waitForStep(1, name = "NeverAppears")); add(clickStep(id = 9, name = "Next")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("problem", requiredAns["status"]!!.jsonPrimitive.content)
        assertEquals("target_not_appeared", requiredAns["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertEquals(1, requiredAns["steps"]!!.jsonArray.size)
        assertTrue(platform.clickedNodes.isEmpty())

        clock.set(0L)
        val optionalAns = actions.executeSteps(
            steps = buildJsonArray { add(waitForStep(1, name = "NeverAppears", optional = true)); add(clickStep(id = 9, name = "Next")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("done", optionalAns["status"]!!.jsonPrimitive.content)
        assertFalse(optionalAns["steps"]!!.jsonArray[0].jsonObject["ok"]!!.jsonPrimitive.boolean)
        assertEquals(listOf(9), platform.clickedNodes)
    }

    @Test
    fun waitForChangeWakesEarlyOnVisualChangeAndFailsWithoutChange() = runBlocking {
        val calls = AtomicInteger(0)
        val dynamicEyes = FakeEyesPlatform(
            observation = null,
            onCapture = {
                val rev = if (calls.incrementAndGet() >= 3) 2L else 1L
                val fill = if (rev == 2L) 140.toByte() else 0.toByte()
                EyesCapturedFrame(CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1), byteArrayOf(1, 2, rev.toByte()), ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { fill }, visualRevision = rev)
            },
        )
        val platform = FakeHandsPlatform(observation = observation(listOf(buttonEl(id = 4, label = "Proceed"))))
        val changedAns = newActions(dynamicEyes, platform).executeSteps(
            steps = buildJsonArray { add(waitForStep(5)); add(clickStep(id = 4, name = "Proceed")) },
            owner = testOwner(),
            context = ActionExecutionContext(),
            resolvedTargets = mutableListOf(),
        ).body
        assertEquals("done", changedAns["status"]!!.jsonPrimitive.content)
        assertEquals(listOf(4), platform.clickedNodes)

        platform.clickedNodes.clear()
        val clock = AtomicLong(0L)
        val unchangedAns = newActions(FakeEyesPlatform(observation = observation(emptyList())), platform) { clock.getAndAdd(600L) }
            .executeSteps(
                steps = buildJsonArray { add(waitForStep(1)); add(clickStep(id = 4, name = "Proceed")) },
                owner = testOwner(),
                context = ActionExecutionContext(),
                resolvedTargets = mutableListOf(),
            ).body
        assertEquals("problem", unchangedAns["status"]!!.jsonPrimitive.content)
        assertEquals("no_visible_change", unchangedAns["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.clickedNodes.isEmpty())
    }

    @Test
    fun waitForTargetCancellationAbortsImmediatelyWithoutDependentSteps() {
        val obs = observation(listOf(buttonEl(id = 3, label = "After")))
        val platform = FakeHandsPlatform(observation = obs)
        val hands = AndroidHostHands(AndroidHostEyes(FakeEyesPlatform(observation = obs)), platform)
        val finished = CountDownLatch(1)
        val answerRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            answerRef.set(
                hands.handleCall(
                    "hands.execute",
                    buildJsonObject {
                        put("call", "w-cancel"); put("tool", "act"); put("include_view", false)
                        put("work", buildJsonObject {
                            put("kind", "steps")
                            put("plan", buildJsonObject {
                                put("steps", buildJsonArray { add(waitForStep(30, name = "MissingItem")); add(clickStep(id = 3, name = "After")) })
                            })
                        })
                    },
                ).jsonObject["answer"]!!.jsonObject,
            )
            finished.countDown()
        }
        val deadline = System.currentTimeMillis() + 1_000L
        while (hands.activeJobCount() == 0 && System.currentTimeMillis() < deadline) Thread.sleep(5)
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke") })
        assertTrue("targeted wait_for must abort quickly on cancel", finished.await(2, TimeUnit.SECONDS))
        worker.join(1_000)
        assertEquals("stopped", answerRef.get()!!["status"]!!.jsonPrimitive.content)
        assertTrue(platform.clickedNodes.isEmpty())
    }

    private fun newActions(eyesPlatform: EyesPlatform, handsPlatform: HandsPlatform, clockMs: () -> Long = System::currentTimeMillis) =
        AndroidHostHandsActions(AndroidHostEyes(eyesPlatform), handsPlatform, isCancelled = { false }, waitPollIntervalMs = 10L, toggleSettleMs = 0L, clockMs = clockMs)

    private fun testOwner() = PhoneControlEffectOwner(PhoneControlOperationId(1L, 1L, "f3"))

    private fun switchStep(on: Boolean, id: Int? = null, name: String? = null, point: Pair<Double, Double>? = null) = buildJsonObject {
        put("action", buildJsonObject { put("kind", "switch"); put("on", on) })
        put("target", buildJsonObject {
            if (id != null) put("id", id) else put("id", JsonNull)
            if (name != null) put("name", name) else put("name", JsonNull)
            if (point != null) put("point", buildJsonArray { add(point.first); add(point.second) }) else put("point", JsonNull)
        })
        put("optional", false)
    }

    private fun waitForStep(seconds: Int, id: Int? = null, name: String? = null, optional: Boolean = false) = buildJsonObject {
        put("action", buildJsonObject { put("kind", "wait_for"); put("seconds", seconds) })
        put("target", buildJsonObject {
            if (id != null) put("id", id) else put("id", JsonNull)
            if (name != null) put("name", name) else put("name", JsonNull)
            put("point", JsonNull)
        })
        put("optional", optional)
    }

    private fun clickStep(id: Int? = null, name: String? = null) = buildJsonObject {
        put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
        put("target", buildJsonObject {
            if (id != null) put("id", id) else put("id", JsonNull)
            if (name != null) put("name", name) else put("name", JsonNull)
            put("point", JsonNull)
        })
        put("optional", false)
    }

    private fun observation(elements: List<AccessibilityElement>, generation: Long = 1L) = AccessibilityObservation(
        generation = generation, observedAtMs = 100L, displayRotation = 0, densityDpi = 420,
        windows = listOf(AccessibilityWindowSnapshot(1, 0, 1, "application", "Settings", "com.example.app", active = true, focused = true, bounds = TargetBounds(0, 0, 1080, 2400))),
        elements = elements, truncated = false,
    )

    private fun toggleEl(
        id: Int,
        label: String?,
        checked: Boolean?,
        viewId: String = "com.example.app:id/sw_$id",
        nodeIdentity: String = "1:0.$id:$viewId",
        actions: Set<String> = setOf("click"),
        bounds: TargetBounds = TargetBounds(20, 100, 300, 180),
    ) = AccessibilityElement(
        id, "switch", label, null, null, null, viewId, "com.example.app", "android.widget.Switch", bounds, actions,
        enabled = true, visible = true, focused = false, selected = false, checked = checked, isProtected = false, controllerOwned = false,
        target = PhoneControlTargetIdentity(1L, 0, 1L, "com.example.app", nodeIdentity, bounds, 100L),
    )

    private fun buttonEl(id: Int, label: String, bounds: TargetBounds = TargetBounds(20, 100, 260, 180)) = AccessibilityElement(
        id, "button", label, null, null, null, "com.example.app:id/btn_$id", "com.example.app", "android.widget.Button", bounds, setOf("click"),
        enabled = true, visible = true, focused = false, selected = false, checked = null, isProtected = false, controllerOwned = false,
        target = PhoneControlTargetIdentity(1L, 0, 1L, "com.example.app", "1:btn.$id", bounds, 100L),
    )
}
