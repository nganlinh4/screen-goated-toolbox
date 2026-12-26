package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Round 4 TDD regression tests for Android P1 Findings #1, #3, and #4.
 */
class AndroidHostRound4P1RegressionTest {

    // ── Finding #1: Targeted replacement focus verification ──────────────────

    @Test
    fun round4_f1_pointOutsideOldFocusedEditorWithAppRefusesReplace() {
        val oldEditor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 200, 100))
        val obs = sampleObs(PKG, "Workspace", listOf(oldEditor), gen = 1L)
        val platform = Round4Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val ans = executeHands(
            hands, gen = 1L, call = "r4-f1-with-app",
            work = replaceWork(app = "Example App", text = "new", target = pointTarget(700, 700)),
        )
        assertEquals("problem", ans.coreStatus())
        assertEquals("focus_not_on_target", firstStepCode(ans))
        assertEquals(0, platform.typeWrites.size)
        assertEquals(1, platform.tapPoints.size)
    }

    @Test
    fun round4_f1_pointOutsideOldFocusedEditorWithoutAppRefusesReplace() {
        val oldEditor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 200, 100))
        val obs = sampleObs(PKG, "Workspace", listOf(oldEditor), gen = 1L)
        val platform = Round4Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val ans = executeHands(
            hands, gen = 1L, call = "r4-f1-no-app",
            work = replaceWork(app = null, text = "new", target = pointTarget(700, 700)),
        )
        assertEquals("problem", ans.coreStatus())
        assertEquals("focus_not_on_target", firstStepCode(ans))
        assertEquals(0, platform.typeWrites.size)
        assertEquals(1, platform.tapPoints.size)
    }

    @Test
    fun round4_f1_focusChangesToWrongEditorDuringHoldAfterTargetedTapRefusesReplace() {
        val oldEditor = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 200, 100))
        val newEditor = editorEl(id = 2, label = "Editor B", focused = false, bounds = TargetBounds(100, 400, 900, 520))
        val wrongEditor = editorEl(id = 3, label = "Editor C", focused = false, bounds = TargetBounds(100, 650, 900, 760))
        val beforeObs = sampleObs(PKG, "Workspace", listOf(oldEditor, newEditor, wrongEditor), gen = 1L)
        val afterTapObs = sampleObs(
            PKG, "Workspace",
            listOf(oldEditor.copy(focused = false), newEditor.copy(focused = true), wrongEditor),
            gen = 2L,
        )
        val wrongFocusObs = sampleObs(
            PKG, "Workspace",
            listOf(oldEditor.copy(focused = false), newEditor, wrongEditor.copy(focused = true)),
            gen = 3L,
        )
        val platform = Round4Platform(beforeObs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(beforeObs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val held = CountDownLatch(1)
        platform.onTap = { _, _, _ ->
            platform.observation = afterTapObs
            hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            held.countDown()
            ActionOutcome(true, "ok")
        }

        val done = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ansRef.set(
                executeHands(
                    hands, gen = 1L, call = "r4-f1-hold-shift",
                    work = replaceWork(app = "Example App", text = "new", target = pointTarget(700, 700)),
                ),
            )
            done.countDown()
        }
        assertTrue(held.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        platform.observation = wrongFocusObs
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(done.await(2, TimeUnit.SECONDS))
        worker.join(1_000)

        assertEquals("problem", ansRef.get()!!.coreStatus())
        assertEquals("focus_not_on_target", firstStepCode(ansRef.get()!!))
        assertEquals(0, platform.typeWrites.size)
    }

    @Test
    fun round4_f1_ambiguousFocusedEditorsRefusesReplace() {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 100))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = true, bounds = TargetBounds(10, 200, 400, 300))
        val obs = sampleObs(PKG, "Workspace", listOf(ed1, ed2), gen = 1L)
        val platform = Round4Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        for (app in listOf("Example App", null)) {
            val ans = executeHands(
                hands, gen = 1L, call = "r4-f1-ambig-$app",
                work = replaceWork(app = app, text = "new", target = pointTarget(700, 700)),
            )
            assertEquals("problem", ans.coreStatus())
            assertEquals("focus_not_on_target", firstStepCode(ans))
            assertEquals(0, platform.typeWrites.size)
        }
    }

    @Test
    fun round4_f1_validTargetedAndUntargetedEditsStillSucceed() {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 300, 120))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = false, bounds = TargetBounds(100, 1500, 900, 1750))
        val obs1 = sampleObs(PKG, "Workspace", listOf(ed1, ed2), gen = 1L)
        val obs2 = sampleObs(PKG, "Workspace", listOf(ed1.copy(focused = false), ed2.copy(focused = true)), gen = 2L)

        // 1. Point directly inside ed2 moves focus to ed2 -> succeeds with ed2 target.
        val p1 = Round4Platform(obs1)
        val e1 = AndroidHostEyes(FakeEyesPlatform(obs1))
        val h1 = AndroidHostHands(e1, p1)
        noteShown(h1, e1)
        p1.onTap = { _, _, _ -> p1.observation = obs2; ActionOutcome(true, "ok") }
        val pointInsideAns = executeHands(
            h1, gen = 1L, call = "r4-f1-valid-point-in",
            work = replaceWork(app = "Example App", text = "inside", target = pointTarget(460, 680)),
        )
        assertEquals("done", pointInsideAns.coreStatus())
        assertEquals(1, p1.typeWrites.size)
        assertEquals("1:2", p1.typeWrites[0].expectedTarget?.nodeOrDocumentIdentity)

        // 2. Point outside old focused editor that genuinely moves focus to new ed2 -> succeeds with ed2 target.
        val p2 = Round4Platform(obs1)
        val e2 = AndroidHostEyes(FakeEyesPlatform(obs1))
        val h2 = AndroidHostHands(e2, p2)
        noteShown(h2, e2)
        p2.onTap = { _, _, _ -> p2.observation = obs2; ActionOutcome(true, "ok") }
        val movedFocusAns = executeHands(
            h2, gen = 2L, call = "r4-f1-valid-moved",
            work = replaceWork(app = null, text = "moved", target = pointTarget(700, 300)),
        )
        assertEquals("done", movedFocusAns.coreStatus())
        assertEquals(1, p2.typeWrites.size)
        assertEquals("1:2", p2.typeWrites[0].expectedTarget?.nodeOrDocumentIdentity)

        // 3. Untargeted edit writes to the single focused editor (with and without app).
        val p3 = Round4Platform(obs1)
        val e3 = AndroidHostEyes(FakeEyesPlatform(obs1))
        val h3 = AndroidHostHands(e3, p3)
        noteShown(h3, e3)
        val untargetedNoApp = executeHands(h3, gen = 3L, call = "r4-f1-untargeted-noapp", work = replaceWork(null, "u1"))
        val untargetedWithApp = executeHands(h3, gen = 4L, call = "r4-f1-untargeted-app", work = replaceWork("Example App", "u2"))
        assertEquals("done", untargetedNoApp.coreStatus())
        assertEquals("done", untargetedWithApp.coreStatus())
        assertEquals(listOf("u1", "u2"), p3.typeWrites.map { it.text })
    }

    // ── Finding #3: Hold inside one step blocks new dispatches ───────────────

    @Test
    fun round4_f3_holdTriggeredInsideNodeActionBlocksFallbackTapUntilReleaseAndRevalidates() {
        val btn = sampleEl(id = 1, role = "button", label = "Save", pkg = PKG)
        val obs = sampleObs(PKG, "Workspace", listOf(btn), gen = 1L)

        // Part A: hold release with target still valid -> 0 taps while held, 1 tap after release, done.
        val pValid = Round4Platform(obs)
        val eValid = AndroidHostEyes(FakeEyesPlatform(obs))
        val hValid = AndroidHostHands(eValid, pValid)
        noteShown(hValid, eValid)
        val actEntered = CountDownLatch(1)
        pValid.onActNode = { _, _ ->
            hValid.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            actEntered.countDown()
            ActionOutcome(false, "action_rejected", "rejected", certainty = HandsEffectCertainty.PROVEN_NO_EFFECT)
        }
        val finishedValid = CountDownLatch(1)
        val ansValid = AtomicReference<JsonObject?>(null)
        val wValid = thread {
            ansValid.set(executeHands(hValid, gen = 1L, call = "r4-f3-fb-ok", work = clickWork(1, "Save")))
            finishedValid.countDown()
        }
        assertTrue(actEntered.await(2, TimeUnit.SECONDS))
        assertFalse("fallback tap must stay blocked while held", finishedValid.await(150, TimeUnit.MILLISECONDS))
        assertEquals(0, pValid.tapPoints.size)
        hValid.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(finishedValid.await(2, TimeUnit.SECONDS))
        wValid.join(1_000)
        assertEquals("done", ansValid.get()!!.coreStatus())
        assertEquals(1, pValid.tapPoints.size)

        // Part B: target disappears while held -> 0 fallback taps, problem.
        val pGone = Round4Platform(obs)
        val eGone = AndroidHostEyes(FakeEyesPlatform(obs))
        val hGone = AndroidHostHands(eGone, pGone)
        noteShown(hGone, eGone)
        val goneEntered = CountDownLatch(1)
        pGone.onActNode = { _, _ ->
            hGone.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            goneEntered.countDown()
            ActionOutcome(false, "action_rejected", "rejected", certainty = HandsEffectCertainty.PROVEN_NO_EFFECT)
        }
        val finishedGone = CountDownLatch(1)
        val ansGone = AtomicReference<JsonObject?>(null)
        val wGone = thread {
            ansGone.set(executeHands(hGone, gen = 2L, call = "r4-f3-fb-gone", work = clickWork(1, "Save")))
            finishedGone.countDown()
        }
        assertTrue(goneEntered.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        assertEquals(0, pGone.tapPoints.size)
        pGone.observation = sampleObs(PKG, "Workspace", emptyList(), gen = 2L)
        hGone.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(finishedGone.await(2, TimeUnit.SECONDS))
        wGone.join(1_000)
        assertEquals("problem", ansGone.get()!!.coreStatus())
        assertEquals(0, pGone.tapPoints.size)

        // Part C: screen goes stale while held -> 0 fallback taps, stale_target.
        val beforeFrame = EyesCapturedFrame(
            CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1), byteArrayOf(1),
            ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { 0 }, visualRevision = 1L,
        )
        val afterFrame = EyesCapturedFrame(
            CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1), byteArrayOf(2),
            ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { 180.toByte() }, visualRevision = 2L,
        )
        var frameChanged = false
        val pStale = Round4Platform(obs)
        val eStale = AndroidHostEyes(FakeEyesPlatform(obs, onCapture = { if (!frameChanged) beforeFrame else afterFrame }))
        val hStale = AndroidHostHands(eStale, pStale)
        noteShown(hStale, eStale)
        val staleEntered = CountDownLatch(1)
        pStale.onActNode = { _, _ ->
            hStale.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            staleEntered.countDown()
            ActionOutcome(false, "action_rejected", "rejected", certainty = HandsEffectCertainty.PROVEN_NO_EFFECT)
        }
        val finishedStale = CountDownLatch(1)
        val ansStale = AtomicReference<JsonObject?>(null)
        val wStale = thread {
            ansStale.set(executeHands(hStale, gen = 3L, call = "r4-f3-fb-stale", work = clickWork(1, "Save")))
            finishedStale.countDown()
        }
        assertTrue(staleEntered.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        assertEquals(0, pStale.tapPoints.size)
        frameChanged = true
        hStale.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(finishedStale.await(2, TimeUnit.SECONDS))
        wStale.join(1_000)
        assertEquals("problem", ansStale.get()!!.coreStatus())
        assertEquals("stale_target", firstStepCode(ansStale.get()!!))
        assertEquals(0, pStale.tapPoints.size)
    }

    @Test
    fun round4_f3_holdInsideFourNotchScrollPausesRemainingThreeNotchesUntilRelease() {
        val list = sampleEl(id = 3, role = "scroll_container", label = "Feed", pkg = PKG, actions = setOf("scroll_forward"))
        val obs = sampleObs(PKG, "Workspace", listOf(list), gen = 1L)
        val platform = Round4Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val notch1Done = CountDownLatch(1)
        val scrollCalls = AtomicInteger(0)
        platform.onScrollNode = { _, _ ->
            val n = scrollCalls.incrementAndGet()
            if (n == 1) {
                hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                notch1Done.countDown()
            }
            true
        }
        val scrollWork = stepsWork(
            planStep(buildJsonObject { put("kind", "scroll"); put("direction", "down"); put("notches", 4) }),
        )
        val finished = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ansRef.set(executeHands(hands, gen = 1L, call = "r4-f3-scroll", work = scrollWork))
            finished.countDown()
        }
        assertTrue(notch1Done.await(2, TimeUnit.SECONDS))
        assertFalse("remaining notches must pause while held", finished.await(150, TimeUnit.MILLISECONDS))
        assertEquals("only notch 1 may run while held", 1, scrollCalls.get())
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(finished.await(2, TimeUnit.SECONDS))
        worker.join(1_000)
        assertEquals("done", ansRef.get()!!.coreStatus())
        assertEquals("all 4 notches must run after release", 4, scrollCalls.get())
    }

    @Test
    fun round4_f3_retireWhileHeldMidStepAbortsFallbackAndScrollWithZeroFurtherDispatches() {
        // Fallback path retired while held.
        val btn = sampleEl(id = 1, role = "button", label = "Save", pkg = PKG)
        val btnObs = sampleObs(PKG, "Workspace", listOf(btn), gen = 1L)
        val pBtn = Round4Platform(btnObs)
        val eBtn = AndroidHostEyes(FakeEyesPlatform(btnObs))
        val hBtn = AndroidHostHands(eBtn, pBtn)
        noteShown(hBtn, eBtn)
        val fbEntered = CountDownLatch(1)
        pBtn.onActNode = { _, _ ->
            hBtn.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            fbEntered.countDown()
            ActionOutcome(false, "action_rejected", "rejected", certainty = HandsEffectCertainty.PROVEN_NO_EFFECT)
        }
        val fbDone = CountDownLatch(1)
        val fbAns = AtomicReference<JsonObject?>(null)
        val fbWorker = thread {
            fbAns.set(executeHands(hBtn, gen = 1L, call = "r4-f3-ret-fb", work = clickWork(1, "Save")))
            fbDone.countDown()
        }
        assertTrue(fbEntered.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        assertEquals(0, pBtn.tapPoints.size)
        hBtn.retire("user_spoke", retiredGen = 1L)
        assertTrue(fbDone.await(2, TimeUnit.SECONDS))
        fbWorker.join(1_000)
        assertEquals("stopped", fbAns.get()!!.coreStatus())
        assertEquals(0, pBtn.tapPoints.size)

        // Scroll path retired while held.
        val list = sampleEl(id = 3, role = "scroll_container", label = "Feed", pkg = PKG, actions = setOf("scroll_forward"))
        val listObs = sampleObs(PKG, "Workspace", listOf(list), gen = 1L)
        val pScr = Round4Platform(listObs)
        val eScr = AndroidHostEyes(FakeEyesPlatform(listObs))
        val hScr = AndroidHostHands(eScr, pScr)
        noteShown(hScr, eScr)
        val scrEntered = CountDownLatch(1)
        val scrCalls = AtomicInteger(0)
        pScr.onScrollNode = { _, _ ->
            if (scrCalls.incrementAndGet() == 1) {
                hScr.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                scrEntered.countDown()
            }
            true
        }
        val scrWork = stepsWork(
            planStep(buildJsonObject { put("kind", "scroll"); put("direction", "down"); put("notches", 4) }),
        )
        val scrDone = CountDownLatch(1)
        val scrAns = AtomicReference<JsonObject?>(null)
        val scrWorker = thread {
            scrAns.set(executeHands(hScr, gen = 2L, call = "r4-f3-ret-scr", work = scrWork))
            scrDone.countDown()
        }
        assertTrue(scrEntered.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        assertEquals(1, scrCalls.get())
        hScr.retire("user_spoke", retiredGen = 2L)
        assertTrue(scrDone.await(2, TimeUnit.SECONDS))
        scrWorker.join(1_000)
        assertEquals("stopped", scrAns.get()!!.coreStatus())
        assertEquals(1, scrCalls.get())
    }

    // ── Finding #4: Drag resolution, staleness, rejection, and vetting ───────

    @Test
    fun round4_f4_dragRawPointWithDenyingVetBlocksSwipe() {
        val obs = sampleObs(PKG, "Workspace", emptyList(), gen = 1L)
        val platform = Round4Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val vetCalls = AtomicInteger(0)
        val hands = AndroidHostHands(
            eyes, platform,
            vetResolvedTarget = {
                vetCalls.incrementAndGet()
                ResolvedTargetVetOutcome.Denied("denied start", doubted = true)
            },
        )
        noteShown(hands, eyes)

        val ans = executeHands(
            hands, gen = 1L, call = "r4-f4-deny",
            work = stepsWork(dragStep(from = pointTarget(200, 300), to = pointTarget(600, 300))),
        )
        assertEquals("problem", ans.coreStatus())
        assertEquals("wrong_target", firstStepCode(ans))
        assertEquals(1, vetCalls.get())
        assertEquals(0, platform.swipes.size)
    }

    @Test
    fun round4_f4_dragWithBroadFrameChangeReturnsStaleTargetAndZeroSwipes() {
        val obs = sampleObs(PKG, "Workspace", emptyList(), gen = 1L)
        val beforeFrame = EyesCapturedFrame(
            CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1), byteArrayOf(1),
            ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { 0 }, visualRevision = 1L,
        )
        val afterFrame = EyesCapturedFrame(
            CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1), byteArrayOf(2),
            ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { 180.toByte() }, visualRevision = 2L,
        )
        var captures = 0
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs, onCapture = { if (++captures == 1) beforeFrame else afterFrame }))
        val platform = Round4Platform(obs)
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val ans = executeHands(
            hands, gen = 1L, call = "r4-f4-stale",
            work = stepsWork(dragStep(from = pointTarget(200, 300), to = pointTarget(600, 300))),
        )
        assertEquals("problem", ans.coreStatus())
        assertEquals("stale_target", firstStepCode(ans))
        assertEquals(0, platform.swipes.size)
    }

    @Test
    fun round4_f4_optionalDragOnRejectedStartIdStopsPlanAndSkipsFollowUp() {
        val startBtn = sampleEl(id = 1, role = "button", label = "Card A", pkg = PKG, bounds = TargetBounds(20, 100, 220, 200))
        val destBtn = sampleEl(id = 2, role = "button", label = "Slot B", pkg = PKG, bounds = TargetBounds(400, 100, 600, 200))
        val followBtn = sampleEl(id = 3, role = "button", label = "Next", pkg = PKG, bounds = TargetBounds(20, 400, 220, 500))
        val obs = sampleObs(PKG, "Workspace", listOf(startBtn, destBtn, followBtn), gen = 1L)
        val platform = Round4Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val ans = executeWithRejected(
            hands = hands, gen = 1L, call = "r4-f4-rej",
            rejected = listOf(rejectedEntry(name = "Card A", kind = "button", mark = "$PKG:id/el_1")),
            work = stepsWork(
                dragStep(from = idTarget(1, "Card A"), to = idTarget(2, "Slot B"), optional = true),
                planStep(
                    buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
                    idTarget(3, "Next"),
                ),
            ),
        )
        assertEquals("problem", ans.coreStatus())
        assertEquals(1, ans["steps"]!!.jsonArray.size)
        assertEquals("target_rejected", firstStepCode(ans))
        assertEquals(0, platform.swipes.size)
        assertEquals(0, platform.actNodeCalls.size)
    }

    @Test
    fun round4_f4_dragToEndpointDenialAndBatchOptionalRefusalBlockEffects() {
        val startBtn = sampleEl(id = 1, role = "button", label = "Card A", pkg = PKG, bounds = TargetBounds(20, 100, 220, 200))
        val obs = sampleObs(PKG, "Workspace", listOf(startBtn), gen = 1L)
        val platform = Round4Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val vetCalls = AtomicInteger(0)
        val hands = AndroidHostHands(
            eyes, platform,
            vetResolvedTarget = {
                vetCalls.incrementAndGet()
                ResolvedTargetVetOutcome.Denied("denied destination", doubted = true)
            },
        )
        noteShown(hands, eyes)

        val endDenied = executeHands(
            hands, gen = 1L, call = "r4-f4-end-deny",
            work = stepsWork(dragStep(from = idTarget(1, "Card A"), to = pointTarget(700, 300))),
        )
        assertEquals("problem", endDenied.coreStatus())
        assertEquals("wrong_target", firstStepCode(endDenied))
        assertEquals(1, vetCalls.get())
        assertEquals(0, platform.swipes.size)

        // Batch row 1 optional drag on rejected start ID must stop row 1 and skip row 2.
        val followBtn = sampleEl(id = 3, role = "button", label = "Next", pkg = PKG, bounds = TargetBounds(20, 400, 220, 500))
        val batchObs = sampleObs(PKG, "Workspace", listOf(startBtn, followBtn), gen = 1L)
        val batchPlatform = Round4Platform(batchObs)
        val batchEyes = AndroidHostEyes(FakeEyesPlatform(batchObs))
        val batchHands = AndroidHostHands(batchEyes, batchPlatform)
        noteShown(batchHands, batchEyes)
        val batchWork = buildJsonObject {
            put("kind", "batch")
            put("batch", buildJsonObject {
                put("passes", buildJsonObject {
                    put("kind", "rows")
                    put("passes", buildJsonArray {
                        add(buildJsonObject {
                            put("label", "row 1")
                            put("steps", buildJsonArray {
                                add(dragStep(from = idTarget(1, "Card A"), to = pointTarget(700, 300), optional = true))
                            })
                        })
                        add(buildJsonObject {
                            put("label", "row 2")
                            put("steps", buildJsonArray {
                                add(planStep(
                                    buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
                                    idTarget(3, "Next"),
                                ))
                            })
                        })
                    })
                })
            })
        }
        val batchAns = executeWithRejected(
            hands = batchHands, gen = 2L, call = "r4-f4-batch-rej",
            rejected = listOf(rejectedEntry(name = "Card A", kind = "button", mark = "$PKG:id/el_1")),
            work = batchWork,
        )
        assertEquals("problem", batchAns.coreStatus())
        assertEquals("target_rejected", batchAns["code"]?.jsonPrimitive?.content)
        assertEquals(0, batchPlatform.swipes.size)
        assertEquals(0, batchPlatform.actNodeCalls.size)
    }

    @Test
    fun round4_f4_optionalMissingDragSkipsAndValidDragSucceeds() {
        val startBtn = sampleEl(id = 1, role = "button", label = "Card A", pkg = PKG, bounds = TargetBounds(20, 100, 220, 200))
        val destBtn = sampleEl(id = 2, role = "button", label = "Slot B", pkg = PKG, bounds = TargetBounds(400, 100, 600, 200))
        val followBtn = sampleEl(id = 3, role = "button", label = "Next", pkg = PKG, bounds = TargetBounds(20, 400, 220, 500))
        val obs = sampleObs(PKG, "Workspace", listOf(startBtn, destBtn, followBtn), gen = 1L)
        val platform = Round4Platform(obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform, vetResolvedTarget = { ResolvedTargetVetOutcome.Allowed })
        noteShown(hands, eyes)

        // Optional drag with genuinely missing target skips and runs follow-up.
        val skippedAns = executeHands(
            hands, gen = 1L, call = "r4-f4-miss-skip",
            work = stepsWork(
                dragStep(from = idTarget(99, "Absent"), to = idTarget(2, "Slot B"), optional = true),
                planStep(
                    buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
                    idTarget(3, "Next"),
                ),
            ),
        )
        assertEquals("done", skippedAns.coreStatus())
        assertEquals(0, platform.swipes.size)
        assertEquals(listOf(3 to AccessibilityActionVerb.CLICK), platform.actNodeCalls)

        // Valid approved drag executes 1 swipe and returns done.
        val validAns = executeHands(
            hands, gen = 2L, call = "r4-f4-valid-drag",
            work = stepsWork(dragStep(from = idTarget(1, "Card A"), to = idTarget(2, "Slot B"))),
        )
        assertEquals("done", validAns.coreStatus())
        assertEquals(1, platform.swipes.size)
    }

    private companion object {
        const val PKG = ROUND4_PKG
    }
}
