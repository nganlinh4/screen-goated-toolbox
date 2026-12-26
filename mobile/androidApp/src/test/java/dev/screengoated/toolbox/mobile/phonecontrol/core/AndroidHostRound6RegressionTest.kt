package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlOperationId
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTextOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.FullSelectionStatus
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.INPUT_HELD_CODE
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.OwnedAccessibilityEffect
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.REPLACE_REJECTED_CODE
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.establishFullSelection
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.executeVerifiedReplacementCommit
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Round 6 TDD regression tests for Android P1 Findings #2 and #3, and P2 Finding #4.
 */
class AndroidHostRound6RegressionTest {

    // ── Finding #2 (P1): Untargeted edit or key must not switch recipients across a hold ──

    @Test
    fun round6_f2_untargetedReplaceBlocksCrossAppAndSameAppEditorSwitchAcrossHold() {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = false, bounds = TargetBounds(10, 300, 400, 460))
        val obs1 = sampleObs(APP_PKG, "Workspace", listOf(ed1, ed2.copy(focused = false)), gen = 1L)
        val sameAppOtherEditor = sampleObs(
            APP_PKG,
            "Workspace",
            listOf(ed1.copy(focused = false), ed2.copy(focused = true)),
            gen = 2L,
        )
        val otherAppEditor = otherSurfaceEditor(
            id = 2,
            pkg = OTHER_PKG,
            windowId = 2L,
            label = "Other Body",
            bounds = TargetBounds(10, 10, 400, 160),
        )
        val otherAppObs = surfaceObs(
            pkg = OTHER_PKG,
            windowId = 2,
            title = "Other App",
            elements = listOf(otherAppEditor),
            gen = 2L,
        )

        val cases = listOf(
            "verify_hold_cross_app" to (false to otherAppObs),
            "verify_hold_same_app_other_editor" to (false to sameAppOtherEditor),
            "provider_hold_cross_app" to (true to otherAppObs),
            "provider_hold_same_app_other_editor" to (true to sameAppOtherEditor),
        )
        for ((name, spec) in cases) {
            val (providerHold, switchedObs) = spec
            val platform = Round6Platform(obs1)
            val eyes = AndroidHostEyes(FakeEyesPlatform(obs1))
            val hands = AndroidHostHands(eyes, platform)
            noteShown(hands, eyes)
            val held = CountDownLatch(1)
            val obsCalls = AtomicInteger(0)
            val attempt = AtomicInteger(0)
            if (!providerHold) {
                platform.onObserve = {
                    if (obsCalls.incrementAndGet() == 2) {
                        hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                        held.countDown()
                        obs1
                    } else platform.observation
                }
            } else {
                platform.onTypeText = { text, replace, surface, target ->
                    if (attempt.incrementAndGet() == 1) {
                        hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                        platform.observation = switchedObs
                        held.countDown()
                        ActionOutcome(false, INPUT_HELD_CODE, "held", false, HandsEffectCertainty.PROVEN_NO_EFFECT)
                    } else {
                        platform.recordWrite(text, replace, surface, target)
                        ActionOutcome(true, "ok")
                    }
                }
            }
            val ans = runAcrossHold(hands, platform, held, switchedObs, "r6-f2-rep-$name", replaceWork(null, "secret"), name)
            assertEquals("$name status", "problem", ans.coreStatus())
            assertTrue("$name code=${firstStepCode(ans)}", firstStepCode(ans) in setOf("focus_not_on_target", "wrong_foreground_app"))
            assertEquals("$name writes", 0, platform.typeWrites.size)
        }
    }

    @Test
    fun round6_f2_untargetedKeyBlocksSurfaceAndEditorSwitchAcrossHold() {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = false, bounds = TargetBounds(10, 300, 400, 460))
        val obs1 = sampleObs(APP_PKG, "Workspace", listOf(ed1, ed2), gen = 1L)
        val otherAppObs = surfaceObs(
            pkg = OTHER_PKG,
            windowId = 2,
            title = "Other App",
            elements = listOf(
                otherSurfaceEditor(2, OTHER_PKG, 2L, "Other Body", TargetBounds(10, 10, 400, 160)),
            ),
            gen = 2L,
        )
        val otherWindowObs = surfaceObs(
            pkg = APP_PKG,
            windowId = 2,
            title = "Modal Window",
            elements = listOf(
                otherSurfaceEditor(2, APP_PKG, 2L, "Modal Body", TargetBounds(10, 10, 400, 160)),
            ),
            gen = 2L,
        )
        val sameSurfaceOtherEditor = sampleObs(
            APP_PKG,
            "Workspace",
            listOf(ed1.copy(focused = false), ed2.copy(focused = true)),
            gen = 2L,
        )

        val cases = listOf(
            "verify_hold_cross_app" to (false to otherAppObs),
            "verify_hold_window_switch" to (false to otherWindowObs),
            "provider_hold_cross_app" to (true to otherAppObs),
            "provider_hold_other_editor" to (true to sameSurfaceOtherEditor),
        )
        for ((name, spec) in cases) {
            val (providerHold, switchedObs) = spec
            val platform = Round6Platform(obs1)
            val eyes = AndroidHostEyes(FakeEyesPlatform(obs1))
            val hands = AndroidHostHands(eyes, platform)
            noteShown(hands, eyes)
            val held = CountDownLatch(1)
            val obsCalls = AtomicInteger(0)
            val attempt = AtomicInteger(0)
            if (!providerHold) {
                platform.onObserve = {
                    if (obsCalls.incrementAndGet() == 1) {
                        hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                        held.countDown()
                        obs1
                    } else platform.observation
                }
            } else {
                platform.onSendKeys = { keys, surface, target ->
                    if (attempt.incrementAndGet() == 1) {
                        hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                        platform.observation = switchedObs
                        held.countDown()
                        ActionOutcome(false, INPUT_HELD_CODE, "held", false, HandsEffectCertainty.PROVEN_NO_EFFECT)
                    } else {
                        platform.recordKey(keys, surface, target)
                        ActionOutcome(true, "ok")
                    }
                }
            }
            val ans = runAcrossHold(hands, platform, held, switchedObs, "r6-f2-key-$name", pressWork(null, "enter"), name)
            assertEquals("$name status", "problem", ans.coreStatus())
            assertTrue("$name code=${firstStepCode(ans)}", firstStepCode(ans) in setOf("focus_not_on_target", "wrong_foreground_app"))
            assertEquals("$name key dispatches", 0, platform.keySends.size)
        }
    }

    @Test
    fun round6_f2_untargetedEditAndKeySucceedOnceWhenRecipientUnchangedAcrossHold() {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val obs1 = sampleObs(APP_PKG, "Workspace", listOf(ed1), gen = 1L)

        // Ordinary untargeted replace and key without any hold succeed once.
        val pNoHold = Round6Platform(obs1)
        val eNoHold = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hNoHold = AndroidHostHands(eNoHold, pNoHold)
        noteShown(hNoHold, eNoHold)
        assertEquals("done", executeHands(hNoHold, 1L, "r6-nohold-rep", replaceWork(null, "hello")).coreStatus())
        assertEquals(1, pNoHold.typeWrites.size)
        assertEquals("done", executeHands(hNoHold, 2L, "r6-nohold-key", pressWork(null, "enter")).coreStatus())
        assertEquals(1, pNoHold.keySends.size)

        // Untargeted replace with hold during verification + unchanged recipient -> 1 write + done.
        val pRep = Round6Platform(obs1)
        val eRep = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hRep = AndroidHostHands(eRep, pRep)
        noteShown(hRep, eRep)
        val repHeld = CountDownLatch(1)
        val repObserves = AtomicInteger(0)
        pRep.onObserve = {
            if (repObserves.incrementAndGet() == 2) {
                hRep.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                repHeld.countDown()
            }
            obs1
        }
        val repAns = runAcrossHold(hRep, pRep, repHeld, obs1, "r6-hold-same-rep", replaceWork(null, "kept"), "same-rep")
        assertEquals("done", repAns.coreStatus())
        assertEquals(1, pRep.typeWrites.size)
        assertEquals("1:1", pRep.typeWrites[0].expectedTarget?.nodeOrDocumentIdentity)

        // Untargeted key with hold during verification + unchanged recipient -> 1 key + done.
        val pKey = Round6Platform(obs1)
        val eKey = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hKey = AndroidHostHands(eKey, pKey)
        noteShown(hKey, eKey)
        val keyHeld = CountDownLatch(1)
        val keyObserves = AtomicInteger(0)
        pKey.onObserve = {
            if (keyObserves.incrementAndGet() == 1) {
                hKey.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                keyHeld.countDown()
            }
            obs1
        }
        val keyAns = runAcrossHold(hKey, pKey, keyHeld, obs1, "r6-hold-same-key", pressWork(null, "enter"), "same-key")
        assertEquals("done", keyAns.coreStatus())
        assertEquals(1, pKey.keySends.size)
        assertEquals(APP_PKG, pKey.keySends[0].expectedSurface?.packageName)
        assertEquals("1:1", pKey.keySends[0].expectedTarget?.nodeOrDocumentIdentity)
    }

    // ── Finding #3 (P1): Hold after primary FILL is scheduled must block write and fallback ──

    @Test
    fun round6_f3_holdAfterPrimaryFillScheduledBlocksWriteAndFallbackThenRevalidatesOnRelease() {
        val editor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val obs1 = sampleObs(APP_PKG, "Workspace", listOf(editor), gen = 1L)
        val platform = Round6Platform(obs1)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val heldFlag = AtomicBoolean(false)
        val scheduled = CountDownLatch(1)
        val releaseCallback = CountDownLatch(1)
        val fillAttempts = AtomicInteger(0)
        val platformWrites = AtomicInteger(0)
        val fallbackCalls = AtomicInteger(0)

        platform.onTypeText = { text, replace, surface, target ->
            executeAndroidTextEntry(
                text = text,
                replace = replace,
                expectedSurface = surface,
                expectedTarget = target,
                focusedTextTarget = { focusSurface -> focusedTargetFrom(platform.observation, focusSurface) },
                fillTarget = { _, _ ->
                    val attempt = fillAttempts.incrementAndGet()
                    runGuardedFillCallback(platformWrites, { heldFlag.get() }) {
                        if (attempt == 1) {
                            scheduled.countDown()
                            assertTrue(releaseCallback.await(2, TimeUnit.SECONDS))
                        }
                    }
                },
                typeTextTarget = { _, _, _ ->
                    fallbackCalls.incrementAndGet()
                    AccessibilityProviderResult.Success(
                        AccessibilityTextOutcome("ok", "accessibility_input_method", 1L, EffectCertainty.VERIFIED, true, true),
                    )
                },
                isCancelled = { false },
                isInputHeld = { heldFlag.get() },
            )
        }

        val done = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ansRef.set(executeHands(hands, 1L, "r6-f3-hold", replaceWork(null, "updated")))
            done.countDown()
        }

        assertTrue("primary FILL must be scheduled", scheduled.await(2, TimeUnit.SECONDS))
        heldFlag.set(true)
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
        releaseCallback.countDown()
        Thread.sleep(80)

        assertEquals("held scheduled primary FILL must perform zero writes", 0, platformWrites.get())
        assertEquals("held scheduled primary FILL must trigger zero fallbacks", 0, fallbackCalls.get())
        assertFalse("action must stay paused while held", done.await(100, TimeUnit.MILLISECONDS))

        heldFlag.set(false)
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(done.await(2, TimeUnit.SECONDS))
        worker.join(1_000)

        assertEquals("done", ansRef.get()!!.coreStatus())
        assertEquals(1, platformWrites.get())
        assertEquals(0, fallbackCalls.get())
    }

    @Test
    fun round6_f3_focusChangeOrRetireAfterPrimaryFillScheduledHoldPreventsWrite() {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = false, bounds = TargetBounds(10, 300, 400, 460))
        val obs1 = sampleObs(APP_PKG, "Workspace", listOf(ed1, ed2), gen = 1L)
        val driftedObs = sampleObs(APP_PKG, "Workspace", listOf(ed1.copy(focused = false), ed2.copy(focused = true)), gen = 2L)

        // Subcase A: focus changes while held after primary FILL was scheduled -> 0 writes, problem.
        val pDrift = Round6Platform(obs1)
        val eDrift = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hDrift = AndroidHostHands(eDrift, pDrift)
        noteShown(hDrift, eDrift)
        val heldFlag = AtomicBoolean(false)
        val scheduled = CountDownLatch(1)
        val resumeCb = CountDownLatch(1)
        val driftWrites = AtomicInteger(0)
        pDrift.onTypeText = { text, replace, surface, target ->
            executeAndroidTextEntry(
                text, replace, surface, target,
                focusedTextTarget = { s -> focusedTargetFrom(pDrift.observation, s) },
                fillTarget = { _, _ ->
                    runGuardedFillCallback(driftWrites, { heldFlag.get() }) {
                        scheduled.countDown()
                        assertTrue(resumeCb.await(2, TimeUnit.SECONDS))
                    }
                },
                typeTextTarget = { _, _, _ -> error("must not fall back") },
                isCancelled = { false },
                isInputHeld = { heldFlag.get() },
            )
        }
        val driftDone = CountDownLatch(1)
        val driftAns = AtomicReference<JsonObject?>(null)
        val driftWorker = thread {
            driftAns.set(executeHands(hDrift, 1L, "r6-f3-drift", replaceWork(null, "secret")))
            driftDone.countDown()
        }
        assertTrue(scheduled.await(2, TimeUnit.SECONDS))
        heldFlag.set(true)
        hDrift.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
        resumeCb.countDown()
        Thread.sleep(60)
        assertEquals(0, driftWrites.get())
        pDrift.observation = driftedObs
        heldFlag.set(false)
        hDrift.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(driftDone.await(2, TimeUnit.SECONDS))
        driftWorker.join(1_000)
        assertEquals("problem", driftAns.get()!!.coreStatus())
        assertEquals(0, driftWrites.get())

        // Subcase B: retire during pause before posted callback executes -> 0 writes, stopped.
        val pRet = Round6Platform(obs1)
        val eRet = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hRet = AndroidHostHands(eRet, pRet)
        noteShown(hRet, eRet)
        val retScheduled = CountDownLatch(1)
        val retResume = CountDownLatch(1)
        val retWrites = AtomicInteger(0)
        pRet.onTypeText = { text, replace, surface, target ->
            executeAndroidTextEntry(
                text, replace, surface, target,
                focusedTextTarget = { s -> focusedTargetFrom(pRet.observation, s) },
                fillTarget = { _, _ ->
                    runGuardedFillCallback(retWrites, { false }) {
                        retScheduled.countDown()
                        assertTrue(retResume.await(2, TimeUnit.SECONDS))
                    }
                },
                typeTextTarget = { _, _, _ -> error("must not fall back") },
                isCancelled = { false },
                isInputHeld = { false },
            )
        }
        val retDone = CountDownLatch(1)
        val retAns = AtomicReference<JsonObject?>(null)
        val retWorker = thread {
            retAns.set(executeHands(hRet, 1L, "r6-f3-ret", replaceWork(null, "secret")))
            retDone.countDown()
        }
        assertTrue(retScheduled.await(2, TimeUnit.SECONDS))
        hRet.retire("user_spoke", retiredGen = 1L)
        retResume.countDown()
        assertTrue(retDone.await(2, TimeUnit.SECONDS))
        retWorker.join(1_000)
        assertEquals("stopped", retAns.get()!!.coreStatus())
        assertEquals(0, retWrites.get())
    }

    // ── Finding #4 (P2): Confirmed selection change must survive held/cancelled/rejected commit ──

    @Test
    fun round6_f4_heldCommitAfterSelectionChangePreservesPartialEffectAndPreventsAutoReplay() = runBlocking {
        val owner = PhoneControlEffectOwner(PhoneControlOperationId(1, 1, "r6-f4-held"))
        val effect = withContext(owner) { OwnedAccessibilityEffect.begin() }
        val commitFailure: AccessibilityProviderResult.Failure
        try {
            var selCalls = 0
            val prepared = establishFullSelection(
                beforeText = "old",
                selectionStart = 3,
                selectionEnd = 3,
                supportsSetSelection = true,
                applySetSelection = { start, end -> selCalls++; start == 0 && end == 3 },
                rereadSelection = { Triple("old", 0, 3) },
                dispatchSelection = effect::dispatchBoolean,
            )
            assertEquals(1, selCalls)
            assertEquals(FullSelectionStatus.ESTABLISHED_BY_ACTION, prepared)

            var commits = 0
            val heldCommit = executeVerifiedReplacementCommit(
                expectedBeforeText = "old",
                rereadSelection = { Triple("old", 0, 3) },
                commitText = { commits++ },
                dispatchCommit = effect::dispatchBoolean,
                isInputHeld = { true },
                selectionChangedByAction = prepared == FullSelectionStatus.ESTABLISHED_BY_ACTION,
            )
            assertEquals(0, commits)
            commitFailure = heldCommit as AccessibilityProviderResult.Failure
            assertEquals(INPUT_HELD_CODE, commitFailure.code)
            assertEquals(EffectCertainty.MAY_HAVE_OCCURRED, commitFailure.effect)
            assertTrue("freshObservationRequired must stay true", commitFailure.freshObservationRequired)
        } finally {
            effect.close()
        }

        val mapped = commitFailure.toActionOutcome()
        assertEquals(HandsEffectCertainty.UNCERTAIN, mapped.certainty)

        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val obs1 = sampleObs(APP_PKG, "Workspace", listOf(ed1), gen = 1L)
        val platform = Round6Platform(obs1)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val providerEntries = AtomicInteger(0)
        platform.onTypeText = { _, _, _, _ ->
            providerEntries.incrementAndGet()
            mapped
        }

        val ans = executeHands(hands, 1L, "r6-f4-no-replay", replaceWork(APP_PKG, "new"))
        assertEquals("problem", ans.coreStatus())
        assertEquals("must not auto-replay after partial selection change", 1, providerEntries.get())
    }

    @Test
    fun round6_f4_cancelledOrRejectedCommitAfterSelectionChangePreservesPartialEffect() = runBlocking {
        // Case A: retired before commit after selection changed (3,3) -> (0,3).
        val ownerCancel = PhoneControlEffectOwner(PhoneControlOperationId(1, 2, "r6-f4-cancel"))
        val effectCancel = withContext(ownerCancel) { OwnedAccessibilityEffect.begin() }
        try {
            val status = establishFullSelection(
                beforeText = "old", selectionStart = 3, selectionEnd = 3, supportsSetSelection = true,
                applySetSelection = { s, e -> s == 0 && e == 3 },
                rereadSelection = { Triple("old", 0, 3) },
                dispatchSelection = effectCancel::dispatchBoolean,
            )
            assertEquals(FullSelectionStatus.ESTABLISHED_BY_ACTION, status)
            ownerCancel.requestCancellation()
            var commits = 0
            val res = executeVerifiedReplacementCommit(
                expectedBeforeText = "old",
                rereadSelection = { Triple("old", 0, 3) },
                commitText = { commits++ },
                dispatchCommit = effectCancel::dispatchBoolean,
                selectionChangedByAction = status == FullSelectionStatus.ESTABLISHED_BY_ACTION,
            ) as AccessibilityProviderResult.Failure
            assertEquals(0, commits)
            assertEquals("operation_cancelled", res.code)
            assertEquals(EffectCertainty.MAY_HAVE_OCCURRED, res.effect)
            assertTrue(res.freshObservationRequired)
        } finally {
            effectCancel.close()
        }

        // Case B: selection collapsed before commit after selection changed (3,3) -> (0,3).
        val ownerReject = PhoneControlEffectOwner(PhoneControlOperationId(1, 3, "r6-f4-collapse"))
        val effectReject = withContext(ownerReject) { OwnedAccessibilityEffect.begin() }
        try {
            val status = establishFullSelection(
                beforeText = "old", selectionStart = 3, selectionEnd = 3, supportsSetSelection = true,
                applySetSelection = { s, e -> s == 0 && e == 3 },
                rereadSelection = { Triple("old", 0, 3) },
                dispatchSelection = effectReject::dispatchBoolean,
            )
            assertEquals(FullSelectionStatus.ESTABLISHED_BY_ACTION, status)
            var commits = 0
            val res = executeVerifiedReplacementCommit(
                expectedBeforeText = "old",
                rereadSelection = { Triple("old", 3, 3) },
                commitText = { commits++ },
                dispatchCommit = effectReject::dispatchBoolean,
                selectionChangedByAction = status == FullSelectionStatus.ESTABLISHED_BY_ACTION,
            ) as AccessibilityProviderResult.Failure
            assertEquals(0, commits)
            assertEquals(REPLACE_REJECTED_CODE, res.code)
            assertEquals(EffectCertainty.MAY_HAVE_OCCURRED, res.effect)
            assertTrue(res.freshObservationRequired)
        } finally {
            effectReject.close()
        }
    }

    @Test
    fun round6_f4_alreadyFullSelectionHeldBeforeCommitStillReportsProvenNoEffect() = runBlocking {
        val owner = PhoneControlEffectOwner(PhoneControlOperationId(1, 4, "r6-f4-already"))
        val effect = withContext(owner) { OwnedAccessibilityEffect.begin() }
        try {
            var selCalls = 0
            val prepared = establishFullSelection(
                beforeText = "old",
                selectionStart = 0,
                selectionEnd = 3,
                supportsSetSelection = true,
                applySetSelection = { _, _ -> selCalls++; true },
                rereadSelection = { Triple("old", 0, 3) },
                dispatchSelection = effect::dispatchBoolean,
            )
            assertEquals(0, selCalls)
            assertEquals(FullSelectionStatus.ALREADY_FULL, prepared)

            var commits = 0
            val held = executeVerifiedReplacementCommit(
                expectedBeforeText = "old",
                rereadSelection = { Triple("old", 0, 3) },
                commitText = { commits++ },
                dispatchCommit = effect::dispatchBoolean,
                isInputHeld = { true },
                selectionChangedByAction = prepared == FullSelectionStatus.ESTABLISHED_BY_ACTION,
            ) as AccessibilityProviderResult.Failure
            assertEquals(0, commits)
            assertEquals(INPUT_HELD_CODE, held.code)
            assertEquals(EffectCertainty.PROVEN_NO_EFFECT, held.effect)
            assertFalse(held.freshObservationRequired)
        } finally {
            effect.close()
        }
    }

    private companion object {
        const val APP_PKG = ROUND5_APP_PKG
        const val OTHER_PKG = ROUND5_OTHER_PKG
    }
}
