package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlOperationId
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.FullSelectionStatus
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.INPUT_HELD_CODE
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.OwnedAccessibilityEffect
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.REPLACE_REJECTED_CODE
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.establishFullSelection
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.executeVerifiedReplacementCommit
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.replaceSelectionUnverified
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
 * Round 5 TDD regression tests for Android P1 Findings #1, #2, and #3.
 */
class AndroidHostRound5P1RegressionTest {

    // ── Finding #1: Replacement must not follow focus into another app/window ──

    @Test
    fun round5_f1_pointReplaceFollowsFocusIntoAnotherAppAcrossHoldRefusesWrite() {
        val oldEditor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 200, 100))
        val initialObs = sampleObs(APP_PKG, "Workspace", listOf(oldEditor), gen = 1L)
        val otherEditor = otherSurfaceEditor(
            id = 2, pkg = OTHER_PKG, windowId = 2L, label = "Other Body", bounds = TargetBounds(10, 10, 200, 100),
        )
        val otherAppObs = surfaceObs(
            pkg = OTHER_PKG, windowId = 2, title = "Other App", elements = listOf(otherEditor), gen = 2L,
        )
        val platform = Round5Platform(initialObs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(initialObs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val held = CountDownLatch(1)
        platform.onTap = {
            hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            platform.observation = otherAppObs
            held.countDown()
            ActionOutcome(true, "ok")
        }

        val done = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ansRef.set(
                executeHands(
                    hands, gen = 1L, call = "r5-f1-other-app",
                    work = replaceWork(app = null, text = "secret", target = pointTarget(700, 700)),
                ),
            )
            done.countDown()
        }
        assertTrue(held.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(done.await(2, TimeUnit.SECONDS))
        worker.join(1_000)

        assertEquals("problem", ansRef.get()!!.coreStatus())
        assertEquals("focus_not_on_target", firstStepCode(ansRef.get()!!))
        assertEquals(0, platform.typeWrites.size)
        assertEquals(1, platform.tapCount.get())
    }

    @Test
    fun round5_f1_windowChangeAloneWithoutPackageChangeCannotEstablishUnlinkedEditor() {
        val oldEditor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 200, 100))
        val initialObs = sampleObs(APP_PKG, "Workspace", listOf(oldEditor), gen = 1L)
        val otherWindowEditor = otherSurfaceEditor(
            id = 2, pkg = APP_PKG, windowId = 2L, label = "Modal Body", bounds = TargetBounds(10, 10, 200, 100),
        )
        val otherWindowObs = surfaceObs(
            pkg = APP_PKG, windowId = 2, title = "Second Window", elements = listOf(otherWindowEditor), gen = 2L,
        )
        val platform = Round5Platform(initialObs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(initialObs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val held = CountDownLatch(1)
        platform.onTap = {
            hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            platform.observation = otherWindowObs
            held.countDown()
            ActionOutcome(true, "ok")
        }

        val done = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ansRef.set(
                executeHands(
                    hands, gen = 1L, call = "r5-f1-window-shift",
                    work = replaceWork(app = null, text = "secret", target = pointTarget(700, 700)),
                ),
            )
            done.countDown()
        }
        assertTrue(held.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(done.await(2, TimeUnit.SECONDS))
        worker.join(1_000)

        assertEquals("problem", ansRef.get()!!.coreStatus())
        assertEquals("focus_not_on_target", firstStepCode(ansRef.get()!!))
        assertEquals(0, platform.typeWrites.size)
    }

    @Test
    fun round5_f1_verifiedSameSurfaceFocusChangeAndUntargetedTypingStillSucceed() {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 300, 120))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = false, bounds = TargetBounds(100, 1500, 900, 1750))
        val obs1 = sampleObs(APP_PKG, "Workspace", listOf(ed1, ed2), gen = 1L)
        val obs2 = sampleObs(APP_PKG, "Workspace", listOf(ed1.copy(focused = false), ed2.copy(focused = true)), gen = 2L)

        val p1 = Round5Platform(obs1)
        val e1 = AndroidHostEyes(FakeEyesPlatform(obs1))
        val h1 = AndroidHostHands(e1, p1)
        noteShown(h1, e1)
        p1.onTap = { p1.observation = obs2; ActionOutcome(true, "ok") }
        val movedAns = executeHands(
            h1, gen = 1L, call = "r5-f1-same-surface",
            work = replaceWork(app = null, text = "moved", target = pointTarget(700, 300)),
        )
        assertEquals("done", movedAns.coreStatus())
        assertEquals(1, p1.typeWrites.size)
        assertEquals("1:2", p1.typeWrites[0].expectedTarget?.nodeOrDocumentIdentity)

        val p2 = Round5Platform(obs1)
        val e2 = AndroidHostEyes(FakeEyesPlatform(obs1))
        val h2 = AndroidHostHands(e2, p2)
        noteShown(h2, e2)
        val untargeted = executeHands(
            h2, gen = 2L, call = "r5-f1-untargeted",
            work = replaceWork(app = null, text = "free"),
        )
        assertEquals("done", untargeted.coreStatus())
        assertEquals(listOf("free"), p2.typeWrites.map { it.text })
    }

    // ── Finding #2: Hold arriving during final verification must block input ──

    @Test
    fun round5_f2_holdDuringFinalObserveDelaysReplaceUntilReleaseAndRevalidates() {
        val editor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val obs = sampleObs(APP_PKG, "Workspace", listOf(editor), gen = 1L)
        val platform = Round5Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val clicked = AtomicBoolean(false)
        val postClickObserves = AtomicInteger(0)
        val heldAtFinal = CountDownLatch(1)
        platform.onActNode = { _, _ ->
            clicked.set(true)
            ActionOutcome(true, "ok", verified = true)
        }
        platform.onObserve = {
            if (clicked.get() && postClickObserves.incrementAndGet() == 2) {
                hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                heldAtFinal.countDown()
            }
            platform.observation
        }

        val done = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ansRef.set(
                executeHands(
                    hands, gen = 1L, call = "r5-f2-replace-hold",
                    work = replaceWork(app = "Example App", text = "updated", target = idTarget(1, "Editor A")),
                ),
            )
            done.countDown()
        }
        assertTrue(heldAtFinal.await(2, TimeUnit.SECONDS))
        assertFalse("replace must stay blocked while held", done.await(150, TimeUnit.MILLISECONDS))
        assertEquals(0, platform.typeWriteCount.get())

        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(done.await(2, TimeUnit.SECONDS))
        worker.join(1_000)

        assertEquals("done", ansRef.get()!!.coreStatus())
        assertEquals(1, platform.typeWriteCount.get())
        assertTrue("final observe must revalidate after release", postClickObserves.get() >= 3)
    }

    @Test
    fun round5_f2_holdDuringFinalObserveForKeyDelaysUntilReleaseAndRevalidates() {
        val editor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val obs = sampleObs(APP_PKG, "Workspace", listOf(editor), gen = 1L)
        val platform = Round5Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val observes = AtomicInteger(0)
        val heldAtFinal = CountDownLatch(1)
        platform.onObserve = {
            if (observes.incrementAndGet() == 2) {
                hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                heldAtFinal.countDown()
            }
            platform.observation
        }

        val done = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ansRef.set(
                executeHands(
                    hands, gen = 1L, call = "r5-f2-key-hold",
                    work = pressWork(app = "Example App", keys = "a"),
                ),
            )
            done.countDown()
        }
        assertTrue(heldAtFinal.await(2, TimeUnit.SECONDS))
        assertFalse("key dispatch must stay blocked while held", done.await(150, TimeUnit.MILLISECONDS))
        assertEquals(0, platform.keySendCount.get())

        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(done.await(2, TimeUnit.SECONDS))
        worker.join(1_000)

        assertEquals("done", ansRef.get()!!.coreStatus())
        assertEquals(1, platform.keySendCount.get())
        assertTrue("key final observe must revalidate after release", observes.get() >= 3)
    }

    @Test
    fun round5_f2_focusChangeDuringFinalVerifyHoldBlocksBothReplaceAndKey() {
        // Case A: replace
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = false, bounds = TargetBounds(10, 300, 400, 460))
        val obs1 = sampleObs(APP_PKG, "Workspace", listOf(ed1, ed2), gen = 1L)
        val driftedObs = sampleObs(APP_PKG, "Workspace", listOf(ed1.copy(focused = false), ed2.copy(focused = true)), gen = 2L)
        val pReplace = Round5Platform(obs1)
        val eReplace = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hReplace = AndroidHostHands(eReplace, pReplace)
        noteShown(hReplace, eReplace)

        val clicked = AtomicBoolean(false)
        val postClick = AtomicInteger(0)
        val replaceHeld = CountDownLatch(1)
        pReplace.onActNode = { _, _ -> clicked.set(true); ActionOutcome(true, "ok", verified = true) }
        pReplace.onObserve = {
            if (clicked.get() && postClick.incrementAndGet() == 2) {
                hReplace.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                replaceHeld.countDown()
            }
            pReplace.observation
        }
        val replaceDone = CountDownLatch(1)
        val replaceAns = AtomicReference<JsonObject?>(null)
        val wReplace = thread {
            replaceAns.set(
                executeHands(
                    hReplace, gen = 1L, call = "r5-f2-drift-replace",
                    work = replaceWork(app = "Example App", text = "updated", target = idTarget(1, "Editor A")),
                ),
            )
            replaceDone.countDown()
        }
        assertTrue(replaceHeld.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        pReplace.observation = driftedObs
        hReplace.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(replaceDone.await(2, TimeUnit.SECONDS))
        wReplace.join(1_000)
        assertEquals("problem", replaceAns.get()!!.coreStatus())
        assertEquals("focus_not_on_target", firstStepCode(replaceAns.get()!!))
        assertEquals(0, pReplace.typeWriteCount.get())

        // Case B: key
        val otherAppObs = surfaceObs(pkg = OTHER_PKG, windowId = 2, title = "Other", elements = emptyList(), gen = 2L)
        val pKey = Round5Platform(obs1)
        val eKey = AndroidHostEyes(FakeEyesPlatform(obs1))
        val hKey = AndroidHostHands(eKey, pKey)
        noteShown(hKey, eKey)
        val keyObserves = AtomicInteger(0)
        val keyHeld = CountDownLatch(1)
        pKey.onObserve = {
            if (keyObserves.incrementAndGet() == 2) {
                hKey.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                keyHeld.countDown()
            }
            pKey.observation
        }
        val keyDone = CountDownLatch(1)
        val keyAns = AtomicReference<JsonObject?>(null)
        val wKey = thread {
            keyAns.set(
                executeHands(
                    hKey, gen = 2L, call = "r5-f2-drift-key",
                    work = pressWork(app = "Example App", keys = "a"),
                ),
            )
            keyDone.countDown()
        }
        assertTrue(keyHeld.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        pKey.observation = otherAppObs
        hKey.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(keyDone.await(2, TimeUnit.SECONDS))
        wKey.join(1_000)
        assertEquals("problem", keyAns.get()!!.coreStatus())
        assertEquals("wrong_foreground_app", firstStepCode(keyAns.get()!!))
        assertEquals(0, pKey.keySendCount.get())
    }

    @Test
    fun round5_f2_retireDuringFinalVerifyHoldAbortsBothReplaceAndKey() {
        val editor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val obs = sampleObs(APP_PKG, "Workspace", listOf(editor), gen = 1L)

        // Case A: replace retired while held during final observe.
        val pReplace = Round5Platform(obs)
        val eReplace = AndroidHostEyes(FakeEyesPlatform(obs))
        val hReplace = AndroidHostHands(eReplace, pReplace)
        noteShown(hReplace, eReplace)
        val clicked = AtomicBoolean(false)
        val postClick = AtomicInteger(0)
        val replaceHeld = CountDownLatch(1)
        pReplace.onActNode = { _, _ -> clicked.set(true); ActionOutcome(true, "ok", verified = true) }
        pReplace.onObserve = {
            if (clicked.get() && postClick.incrementAndGet() == 2) {
                hReplace.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                replaceHeld.countDown()
            }
            pReplace.observation
        }
        val replaceDone = CountDownLatch(1)
        val replaceAns = AtomicReference<JsonObject?>(null)
        val wReplace = thread {
            replaceAns.set(
                executeHands(
                    hReplace, gen = 1L, call = "r5-f2-ret-replace",
                    work = replaceWork(app = "Example App", text = "updated", target = idTarget(1, "Editor A")),
                ),
            )
            replaceDone.countDown()
        }
        assertTrue(replaceHeld.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        assertEquals(0, pReplace.typeWriteCount.get())
        hReplace.retire("user_spoke", retiredGen = 1L)
        assertTrue(replaceDone.await(2, TimeUnit.SECONDS))
        wReplace.join(1_000)
        assertEquals("stopped", replaceAns.get()!!.coreStatus())
        assertEquals(0, pReplace.typeWriteCount.get())

        // Case B: key retired while held during final observe.
        val pKey = Round5Platform(obs)
        val eKey = AndroidHostEyes(FakeEyesPlatform(obs))
        val hKey = AndroidHostHands(eKey, pKey)
        noteShown(hKey, eKey)
        val keyObserves = AtomicInteger(0)
        val keyHeld = CountDownLatch(1)
        pKey.onObserve = {
            if (keyObserves.incrementAndGet() == 2) {
                hKey.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                keyHeld.countDown()
            }
            pKey.observation
        }
        val keyDone = CountDownLatch(1)
        val keyAns = AtomicReference<JsonObject?>(null)
        val wKey = thread {
            keyAns.set(
                executeHands(
                    hKey, gen = 2L, call = "r5-f2-ret-key",
                    work = pressWork(app = "Example App", keys = "a"),
                ),
            )
            keyDone.countDown()
        }
        assertTrue(keyHeld.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        assertEquals(0, pKey.keySendCount.get())
        hKey.retire("user_spoke", retiredGen = 2L)
        assertTrue(keyDone.await(2, TimeUnit.SECONDS))
        wKey.join(1_000)
        assertEquals("stopped", keyAns.get()!!.coreStatus())
        assertEquals(0, pKey.keySendCount.get())
    }

    // ── Finding #3: Replacement fallback selection ownership & verification ──

    @Test
    fun round5_f3_retireBeforeSelectionBlocksActionSetSelectionWithZeroCallbacks() = runBlocking {
        val owner = PhoneControlEffectOwner(PhoneControlOperationId(turnId = 1, responseGeneration = 1, jobId = "r5-f3-ret"))
        val effect = withContext(owner) { OwnedAccessibilityEffect.begin() }
        try {
            owner.requestCancellation()
            var selectionCalls = 0
            val status = establishFullSelection(
                beforeText = "old",
                selectionStart = 3,
                selectionEnd = 3,
                supportsSetSelection = true,
                applySetSelection = { _, _ -> selectionCalls++; true },
                rereadSelection = { Triple("old", 0, 3) },
                dispatchSelection = effect::dispatchBoolean,
            )
            assertEquals("retired owner must block ACTION_SET_SELECTION", 0, selectionCalls)
            assertEquals(FullSelectionStatus.CANCELLED, status)
        } finally {
            effect.close()
        }
    }

    @Test
    fun round5_f3_acceptedSelectionWithUnavailableRereadPreservesMayHaveOccurredAndFreshObservation() {
        var selectionCalls = 0
        val status = establishFullSelection(
            beforeText = "old",
            selectionStart = 3,
            selectionEnd = 3,
            supportsSetSelection = true,
            applySetSelection = { _, _ -> selectionCalls++; true },
            rereadSelection = { null },
        )
        assertEquals(1, selectionCalls)
        assertEquals(FullSelectionStatus.ACCEPTED_UNVERIFIED, status)
        val failure = replaceSelectionUnverified("Selection change could not be verified.")
        assertEquals(REPLACE_REJECTED_CODE, failure.code)
        assertEquals(EffectCertainty.MAY_HAVE_OCCURRED, failure.effect)
        assertTrue(failure.freshObservationRequired)
    }

    @Test
    fun round5_f3_holdBeforeSelectionBlocksActionSetSelectionUntilRelease() = runBlocking {
        val owner = PhoneControlEffectOwner(PhoneControlOperationId(turnId = 1, responseGeneration = 2, jobId = "r5-f3-hold"))
        val effect = withContext(owner) { OwnedAccessibilityEffect.begin() }
        try {
            var held = true
            var selectionCalls = 0
            val blocked = establishFullSelection(
                beforeText = "old",
                selectionStart = 3,
                selectionEnd = 3,
                supportsSetSelection = true,
                applySetSelection = { _, _ -> selectionCalls++; true },
                rereadSelection = { Triple("old", 0, 3) },
                dispatchSelection = effect::dispatchBoolean,
                isInputHeld = { held },
            )
            assertEquals("active hold must block ACTION_SET_SELECTION", 0, selectionCalls)
            assertEquals(FullSelectionStatus.HELD, blocked)
            assertFalse(effect.wasAccepted)

            held = false
            val resumed = establishFullSelection(
                beforeText = "old",
                selectionStart = 3,
                selectionEnd = 3,
                supportsSetSelection = true,
                applySetSelection = { _, _ -> selectionCalls++; true },
                rereadSelection = { Triple("old", 0, 3) },
                dispatchSelection = effect::dispatchBoolean,
                isInputHeld = { held },
            )
            assertEquals(1, selectionCalls)
            assertEquals(FullSelectionStatus.ESTABLISHED_BY_ACTION, resumed)
            assertTrue(effect.wasAccepted)
        } finally {
            effect.close()
        }
    }

    @Test
    fun round5_f3_selectionCollapseBeforeCommitIssuesZeroTextCommits() = runBlocking {
        val owner = PhoneControlEffectOwner(PhoneControlOperationId(turnId = 1, responseGeneration = 3, jobId = "r5-f3-collapse"))
        val effect = withContext(owner) { OwnedAccessibilityEffect.begin() }
        try {
            val prepared = establishFullSelection(
                beforeText = "old",
                selectionStart = 3,
                selectionEnd = 3,
                supportsSetSelection = true,
                applySetSelection = { start, end -> start == 0 && end == 3 },
                rereadSelection = { Triple("old", 0, 3) },
                dispatchSelection = effect::dispatchBoolean,
            )
            assertEquals(FullSelectionStatus.ESTABLISHED_BY_ACTION, prepared)

            var commits = 0
            val collapsed = executeVerifiedReplacementCommit(
                expectedBeforeText = "old",
                rereadSelection = { Triple("old", 3, 3) },
                commitText = { commits++ },
                dispatchCommit = effect::dispatchBoolean,
            )
            assertEquals(0, commits)
            assertTrue(collapsed is AccessibilityProviderResult.Failure)
            val collapsedFail = collapsed as AccessibilityProviderResult.Failure
            assertEquals(REPLACE_REJECTED_CODE, collapsedFail.code)
            assertEquals(EffectCertainty.PROVEN_NO_EFFECT, collapsedFail.effect)

            val driftedText = executeVerifiedReplacementCommit(
                expectedBeforeText = "old",
                rereadSelection = { Triple("older", 0, 5) },
                commitText = { commits++ },
                dispatchCommit = effect::dispatchBoolean,
            )
            assertEquals(0, commits)
            assertEquals(REPLACE_REJECTED_CODE, (driftedText as AccessibilityProviderResult.Failure).code)

            val heldCommit = executeVerifiedReplacementCommit(
                expectedBeforeText = "old",
                rereadSelection = { Triple("old", 0, 3) },
                commitText = { commits++ },
                dispatchCommit = effect::dispatchBoolean,
                isInputHeld = { true },
            )
            assertEquals(0, commits)
            assertEquals(INPUT_HELD_CODE, (heldCommit as AccessibilityProviderResult.Failure).code)

            val validCommit = executeVerifiedReplacementCommit(
                expectedBeforeText = "old",
                rereadSelection = { Triple("old", 0, 3) },
                commitText = { commits++ },
                dispatchCommit = effect::dispatchBoolean,
            )
            assertEquals(1, commits)
            assertTrue(validCommit is AccessibilityProviderResult.Success && validCommit.value)
        } finally {
            effect.close()
        }
    }

    @Test
    fun round5_f2_providerDispatchHelpersRefuseHeldInputWithProvenNoEffect() = runBlocking {
        val owner = PhoneControlEffectOwner(PhoneControlOperationId(turnId = 1, responseGeneration = 4, jobId = "r5-f2-dispatch"))
        var dispatched = 0
        val syncHeld = dispatchWithEffectOwner(
            owner = owner,
            cancelled = { error("must return held, not cancelled") },
            isInputHeld = { true },
            held = ::inputHeldActionOutcome,
        ) { dispatched++; ActionOutcome(true, "ok") }
        assertEquals(0, dispatched)
        assertEquals(INPUT_HELD_CODE, syncHeld.code)
        assertEquals(HandsEffectCertainty.PROVEN_NO_EFFECT, syncHeld.certainty)

        val suspendHeld = dispatchSuspendWithEffectOwner(
            owner = owner,
            cancelled = { error("must return held, not cancelled") },
            isInputHeld = { true },
            held = ::inputHeldActionOutcome,
        ) { dispatched++; ActionOutcome(true, "ok") }
        assertEquals(0, dispatched)
        assertEquals(INPUT_HELD_CODE, suspendHeld.code)
        assertEquals(HandsEffectCertainty.PROVEN_NO_EFFECT, suspendHeld.certainty)
        assertEquals(
            dev.screengoated.toolbox.mobile.phonecontrol.lifecycle.PhoneControlEffectCertainty.PROVEN_NO_EFFECT,
            owner.terminalCertainty(mutatingFallback = true),
        )
    }

    private companion object {
        const val APP_PKG = ROUND5_APP_PKG
        const val OTHER_PKG = ROUND5_OTHER_PKG
    }
}
