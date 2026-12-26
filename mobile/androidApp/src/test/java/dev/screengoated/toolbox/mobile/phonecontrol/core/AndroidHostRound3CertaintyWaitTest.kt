package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Round 3 TDD regression tests for Finding #7 (effect certainty / no retry on uncertain,
 * stale, or blocked toggle & click) and Finding #10 (rejected controls never satisfy
 * targeted `wait_for`).
 */
class AndroidHostRound3CertaintyWaitTest {

    // ── Finding #7: Toggle & click certainty ─────────────────────────────────

    @Test
    fun toggleUncertainPostconditionNeverFallsBackToCoordinateTapAndReobservesDone() {
        val before = switchEl(id = 1, label = "Sync", checked = false, gen = 1L)
        val after = switchEl(id = 1, label = "Sync", checked = true, gen = 2L)
        val platform = CertaintyProbePlatform(sampleObs(PKG, "Settings", listOf(before), gen = 1L))
        platform.actNodeHandler = { _, _ ->
            platform.observation = sampleObs(PKG, "Settings", listOf(after), gen = 2L)
            ActionOutcome(false, "postcondition_not_verified", "Effect may already have happened.")
        }
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = platform.observation))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 1L, call = "t-unc-done", work = switchWork(on = true, id = 1, name = "Sync"))
        assertEquals("done", ans.coreStatus())
        assertEquals(1, platform.actNodeCalls.size)
        assertEquals(0, platform.tapCalls.size)
    }

    @Test
    fun toggleUncertainPostconditionStillWrongReportsProblemWithoutFallback() {
        val before = switchEl(id = 1, label = "Sync", checked = false, gen = 1L)
        val platform = CertaintyProbePlatform(sampleObs(PKG, "Settings", listOf(before), gen = 1L))
        platform.actNodeHandler = { _, _ ->
            ActionOutcome(false, "postcondition_not_verified", "Effect may already have happened.")
        }
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = platform.observation))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 2L, call = "t-unc-fail", work = switchWork(on = true, id = 1, name = "Sync"))
        assertEquals("problem", ans.coreStatus())
        assertEquals("postcondition_not_verified", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertEquals(1, platform.actNodeCalls.size)
        assertEquals(0, platform.tapCalls.size)
    }

    @Test
    fun toggleUnknownStaleAndBlockedNeverFallBackToCoordinateTap() {
        val codes = listOf(
            "postcondition_unavailable",
            "stale_target",
            "stale_frame",
            "os_owned_confirmation",
            "controller_surface_blocked",
            "password_field_blocked",
        )
        codes.forEachIndexed { idx, code ->
            val sw = switchEl(id = 1, label = "Sync", checked = false, gen = 1L)
            val platform = CertaintyProbePlatform(sampleObs(PKG, "Settings", listOf(sw), gen = 1L))
            platform.actNodeHandler = { _, _ -> ActionOutcome(false, code, "blocked/uncertain: $code") }
            val eyes = AndroidHostEyes(FakeEyesPlatform(observation = platform.observation))
            val hands = AndroidHostHands(eyes = eyes, platform = platform)
            noteShown(hands, eyes)

            val ans = executeHands(
                hands,
                gen = idx + 10L,
                call = "t-$code",
                work = switchWork(on = true, id = 1, name = "Sync"),
            )
            assertEquals("toggle $code must fail honestly", "problem", ans.coreStatus())
            assertEquals("toggle $code must call actNode once", 1, platform.actNodeCalls.size)
            assertEquals("toggle $code must issue zero fallback taps", 0, platform.tapCalls.size)
        }
    }

    @Test
    fun clickUncertainStaleAndBlockedNeverFallBackToCoordinateTap() {
        val codes = listOf(
            "postcondition_not_verified",
            "postcondition_unavailable",
            "stale_target",
            "stale_frame",
            "os_owned_confirmation",
            "controller_surface_blocked",
            "password_field_blocked",
        )
        codes.forEachIndexed { idx, code ->
            val btn = sampleEl(id = 2, role = "button", label = "Submit", pkg = PKG)
            val platform = CertaintyProbePlatform(sampleObs(PKG, "Form", listOf(btn), gen = 1L))
            platform.actNodeHandler = { _, _ -> ActionOutcome(false, code, "click error: $code") }
            val eyes = AndroidHostEyes(FakeEyesPlatform(observation = platform.observation))
            val hands = AndroidHostHands(eyes = eyes, platform = platform)
            noteShown(hands, eyes)

            val ans = executeHands(
                hands,
                gen = idx + 30L,
                call = "c-$code",
                work = clickWork(id = 2, name = "Submit"),
            )
            assertEquals("click $code must fail honestly", "problem", ans.coreStatus())
            assertEquals("click $code must call actNode once", 1, platform.actNodeCalls.size)
            assertEquals("click $code must issue zero fallback taps", 0, platform.tapCalls.size)
        }
    }

    @Test
    fun toggleProvenNoEffectWithValidTargetFallsBackToCoordinateTap() {
        val before = switchEl(id = 1, label = "Sync", checked = false, gen = 1L)
        val after = switchEl(id = 1, label = "Sync", checked = true, gen = 2L)
        val platform = CertaintyProbePlatform(sampleObs(PKG, "Settings", listOf(before), gen = 1L))
        platform.actNodeHandler = { _, _ ->
            ActionOutcome(false, "action_rejected", "not accepted", certainty = HandsEffectCertainty.PROVEN_NO_EFFECT)
        }
        platform.tapHandler = {
            platform.observation = sampleObs(PKG, "Settings", listOf(after), gen = 2L)
            ActionOutcome(true, "ok")
        }
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = platform.observation))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 50L, call = "t-pne", work = switchWork(on = true, id = 1, name = "Sync"))
        assertEquals("done", ans.coreStatus())
        assertEquals(1, platform.actNodeCalls.size)
        assertEquals(1, platform.tapCalls.size)
    }

    @Test
    fun clickProvenNoEffectWithValidTargetFallsBackToCoordinateTap() {
        val btn = sampleEl(id = 2, role = "button", label = "Submit", pkg = PKG)
        val platform = CertaintyProbePlatform(sampleObs(PKG, "Form", listOf(btn), gen = 1L))
        platform.actNodeHandler = { _, _ ->
            ActionOutcome(false, "action_rejected", "not accepted", certainty = HandsEffectCertainty.PROVEN_NO_EFFECT)
        }
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = platform.observation))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeHands(hands, gen = 51L, call = "c-pne", work = clickWork(id = 2, name = "Submit"))
        assertEquals("done", ans.coreStatus())
        assertEquals(1, platform.actNodeCalls.size)
        assertEquals(1, platform.tapCalls.size)
    }

    @Test
    fun mapAccessibilityCertaintyPreservesEveryCertaintyClass() {
        assertEquals(HandsEffectCertainty.VERIFIED, mapAccessibilityCertainty("ok", EffectCertainty.VERIFIED))
        assertEquals(
            HandsEffectCertainty.PROVEN_NO_EFFECT,
            mapAccessibilityCertainty("action_rejected", EffectCertainty.PROVEN_NO_EFFECT),
        )
        assertEquals(
            HandsEffectCertainty.UNCERTAIN,
            mapAccessibilityCertainty("postcondition_not_verified", EffectCertainty.MAY_HAVE_OCCURRED),
        )
        assertEquals(
            HandsEffectCertainty.UNCERTAIN,
            mapAccessibilityCertainty("dispatch_failed", EffectCertainty.UNKNOWN),
        )
        assertEquals(
            HandsEffectCertainty.UNCERTAIN,
            mapAccessibilityCertainty("stale_target", EffectCertainty.MAY_HAVE_OCCURRED),
        )
        assertEquals(
            HandsEffectCertainty.STALE,
            mapAccessibilityCertainty("stale_target", EffectCertainty.PROVEN_NO_EFFECT),
        )
        assertEquals(
            HandsEffectCertainty.STALE,
            mapAccessibilityCertainty("stale_frame", EffectCertainty.PROVEN_NO_EFFECT),
        )
        listOf(
            "os_owned_confirmation",
            "controller_surface_blocked",
            "password_field_blocked",
            "operation_cancelled",
            "surface_authority_unknown",
        ).forEach { code ->
            assertEquals(
                code,
                HandsEffectCertainty.BLOCKED,
                mapAccessibilityCertainty(code, EffectCertainty.PROVEN_NO_EFFECT),
            )
        }
    }

    // ── Finding #10: Rejected controls must not satisfy wait_for ────────────

    @Test
    fun waitForRejectedOnlyControlTimesOutWithoutDependentStep() {
        val rejectedBtn = markedButton(id = 5, label = "Confirm", mark = "m_bad", bounds = TargetBounds(20, 100, 300, 180))
        val afterBtn = markedButton(id = 9, label = "Continue", mark = "m_next", bounds = TargetBounds(20, 400, 300, 480))
        val obs = sampleObs(PKG, "Dialog", listOf(rejectedBtn, afterBtn), gen = 1L)
        val platform = CertaintyProbePlatform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeWithRejected(
            hands = hands,
            gen = 1L,
            call = "w-rej-only",
            rejected = listOf(rejectedEntry(name = "Confirm", kind = "button", mark = "m_bad")),
            work = stepsWork(
                waitForStep(seconds = 1, name = "Confirm"),
                clickStep(id = 9, name = "Continue"),
            ),
        )
        assertEquals("problem", ans.coreStatus())
        assertEquals("target_not_appeared", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertEquals(0, platform.actNodeCalls.size)
        assertEquals(0, platform.tapCalls.size)
    }

    @Test
    fun waitForRejectedControlWithDistinctAllowedMatchReturnsDoneEarly() {
        val rejectedBtn = markedButton(id = 5, label = "Confirm", mark = "m_bad", bounds = TargetBounds(20, 100, 300, 180))
        val allowedBtn = markedButton(id = 6, label = "Confirm", mark = "m_good", bounds = TargetBounds(20, 260, 300, 340))
        val afterBtn = markedButton(id = 9, label = "Continue", mark = "m_next", bounds = TargetBounds(20, 420, 300, 500))
        val obs = sampleObs(PKG, "Dialog", listOf(rejectedBtn, allowedBtn, afterBtn), gen = 1L)
        val platform = CertaintyProbePlatform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeWithRejected(
            hands = hands,
            gen = 2L,
            call = "w-rej-plus-allowed",
            rejected = listOf(rejectedEntry(name = "Confirm", kind = "button", mark = "m_bad")),
            work = stepsWork(
                waitForStep(seconds = 2, name = "Confirm"),
                clickStep(id = 9, name = "Continue"),
            ),
        )
        assertEquals("done", ans.coreStatus())
        assertEquals(listOf(9 to AccessibilityActionVerb.CLICK), platform.actNodeCalls)
    }

    @Test
    fun waitForPureIndependentNonControlTextReturnsDoneEarly() {
        val rejectedBtn = markedButton(id = 5, label = "Confirm", mark = "m_bad", bounds = TargetBounds(20, 100, 300, 180))
        val statusText = AccessibilityElement(
            id = 7, role = "text", label = "Saved notice", value = null, hint = null, stateDescription = null,
            viewId = "$PKG:id/notice", packageName = PKG, className = "android.widget.TextView",
            bounds = TargetBounds(20, 260, 400, 320), actions = emptySet(),
            enabled = true, visible = true, focused = false, selected = false, checked = null,
            isProtected = false, controllerOwned = false,
            target = PhoneControlTargetIdentity(1L, 0, 1L, PKG, "1:7", TargetBounds(20, 260, 400, 320), 100L),
        )
        val afterBtn = markedButton(id = 9, label = "Continue", mark = "m_next", bounds = TargetBounds(20, 420, 300, 500))
        val obs = sampleObs(PKG, "Dialog", listOf(rejectedBtn, statusText, afterBtn), gen = 1L)
        val platform = CertaintyProbePlatform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeWithRejected(
            hands = hands,
            gen = 3L,
            call = "w-pure-text",
            rejected = listOf(rejectedEntry(name = "Confirm", kind = "button", mark = "m_bad")),
            work = stepsWork(
                waitForStep(seconds = 2, text = "Saved notice"),
                clickStep(id = 9, name = "Continue"),
            ),
        )
        assertEquals("done", ans.coreStatus())
        assertEquals(listOf(9 to AccessibilityActionVerb.CLICK), platform.actNodeCalls)
    }

    @Test
    fun waitForAbsentTargetTimesOutWithoutDependentStep() {
        val afterBtn = markedButton(id = 9, label = "Continue", mark = "m_next", bounds = TargetBounds(20, 420, 300, 500))
        val obs = sampleObs(PKG, "Dialog", listOf(afterBtn), gen = 1L)
        val platform = CertaintyProbePlatform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val ans = executeWithRejected(
            hands = hands,
            gen = 4L,
            call = "w-absent",
            rejected = emptyList(),
            work = stepsWork(
                waitForStep(seconds = 1, name = "MissingLabel"),
                clickStep(id = 9, name = "Continue"),
            ),
        )
        assertEquals("problem", ans.coreStatus())
        assertEquals("target_not_appeared", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertEquals(0, platform.actNodeCalls.size)
    }

    @Test
    fun waitForRejectedControlCancelledMidWaitStopsImmediately() {
        val rejectedBtn = markedButton(id = 5, label = "Confirm", mark = "m_bad", bounds = TargetBounds(20, 100, 300, 180))
        val afterBtn = markedButton(id = 9, label = "Continue", mark = "m_next", bounds = TargetBounds(20, 420, 300, 500))
        val obs = sampleObs(PKG, "Dialog", listOf(rejectedBtn, afterBtn), gen = 1L)
        val platform = CertaintyProbePlatform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs))
        val hands = AndroidHostHands(eyes = eyes, platform = platform)
        noteShown(hands, eyes)

        val finished = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ansRef.set(
                executeWithRejected(
                    hands = hands,
                    gen = 5L,
                    call = "w-rej-cancel",
                    rejected = listOf(rejectedEntry(name = "Confirm", kind = "button", mark = "m_bad")),
                    work = stepsWork(
                        waitForStep(seconds = 30, name = "Confirm"),
                        clickStep(id = 9, name = "Continue"),
                    ),
                ),
            )
            finished.countDown()
        }
        val deadline = System.currentTimeMillis() + 1_000L
        while (hands.activeJobCount() == 0 && System.currentTimeMillis() < deadline) Thread.sleep(5)
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke"); put("generation", 5L) })
        assertTrue("wait_for on rejected control must abort quickly on cancel", finished.await(2, TimeUnit.SECONDS))
        worker.join(1_000)
        assertEquals("stopped", ansRef.get()!!.coreStatus())
        assertEquals(0, platform.actNodeCalls.size)
    }

    private fun executeWithRejected(
        hands: AndroidHostHands,
        gen: Long,
        call: String,
        rejected: List<JsonObject>,
        work: JsonObject,
    ): JsonObject = hands.handleCall(
        "hands.execute",
        buildJsonObject {
            put("generation", gen)
            put("call", call)
            put("tool", "act")
            put("include_view", false)
            put("rejected_targets", buildJsonArray { rejected.forEach(::add) })
            put("work", work)
        },
    ).jsonObject["answer"]!!.jsonObject

    private fun rejectedEntry(name: String, kind: String, mark: String) = buildJsonObject {
        put("resolved_name", name)
        put("resolved_kind", kind)
        put("owner", PKG)
        put("mark", mark)
    }

    private fun switchWork(on: Boolean, id: Int, name: String) = stepsWork(
        planStep(
            buildJsonObject { put("kind", "switch"); put("on", on) },
            buildJsonObject { put("id", id); put("name", name) },
        ),
    )

    private fun waitForStep(seconds: Int, name: String? = null, text: String? = null) = planStep(
        buildJsonObject {
            put("kind", "wait_for")
            put("seconds", seconds)
            if (text != null) put("text", text)
        },
        buildJsonObject {
            put("id", JsonNull)
            if (name != null) put("name", name) else put("name", JsonNull)
            put("point", JsonNull)
        },
    )

    private fun clickStep(id: Int, name: String) = planStep(
        buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
        buildJsonObject { put("id", id); put("name", name); put("point", JsonNull) },
    )

    private fun switchEl(id: Int, label: String, checked: Boolean, gen: Long): AccessibilityElement {
        val bounds = TargetBounds(20, 100, 300, 180)
        return AccessibilityElement(
            id = id, role = "switch", label = label, value = null, hint = null, stateDescription = null,
            viewId = "$PKG:id/sw_$id", packageName = PKG, className = "android.widget.Switch",
            bounds = bounds, actions = setOf("click"), enabled = true, visible = true, focused = false,
            selected = false, checked = checked, isProtected = false, controllerOwned = false,
            target = PhoneControlTargetIdentity(gen, 0, 1L, PKG, "1:sw.$id", bounds, 100L),
        )
    }

    private fun markedButton(id: Int, label: String, mark: String, bounds: TargetBounds): AccessibilityElement =
        AccessibilityElement(
            id = id, role = "button", label = label, value = null, hint = null, stateDescription = null,
            viewId = mark, packageName = PKG, className = "android.widget.Button",
            bounds = bounds, actions = setOf("click"), enabled = true, visible = true, focused = false,
            selected = false, checked = null, isProtected = false, controllerOwned = false,
            target = PhoneControlTargetIdentity(1L, 0, 1L, PKG, "1:$mark", bounds, 100L),
        )

    private class CertaintyProbePlatform(
        var observation: AccessibilityObservation?,
    ) : HandsPlatform by FakeHandsPlatform(observation = observation) {
        val actNodeCalls = mutableListOf<Pair<Int, AccessibilityActionVerb>>()
        val tapCalls = mutableListOf<Triple<Float, Float, Long?>>()
        var actNodeHandler: (Int, AccessibilityActionVerb) -> ActionOutcome = { _, _ ->
            ActionOutcome(true, "ok", verified = true)
        }
        var tapHandler: () -> ActionOutcome = { ActionOutcome(true, "ok") }

        override suspend fun observe(): AccessibilityObservation? = observation

        override suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome {
            actNodeCalls += targetId to verb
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
            tapCalls += Triple(x, y, expectedVisualRevision)
            return tapHandler()
        }
    }

    private companion object {
        const val PKG = "com.example.app"
    }
}
