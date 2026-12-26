package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlOperationId
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.OwnedAccessibilityEffect
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidHostRound3P1RegressionTest {

    @Test
    fun finding1_actNodeRetireAfterEffectBeginPreventsDispatchAndStops() {
        val el = sampleEl(id = 1, role = "button", label = "Save", pkg = "com.target.app")
        val obs = sampleObs("com.target.app", "Workspace", listOf(el))
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val callbacks = AtomicInteger(0)
        val dispatchResult = AtomicReference<Boolean?>(null)
        lateinit var hands: AndroidHostHands
        var retireDuringAction = true
        val platform = Round3Platform(obs).apply {
            onActNode = { _, _ ->
                val owned = OwnedAccessibilityEffect.begin()
                try {
                    if (retireDuringAction) hands.retire("user_spoke", retiredGen = 1L)
                    val accepted = owned.dispatchBoolean {
                        callbacks.incrementAndGet()
                        true
                    }
                    dispatchResult.set(accepted)
                    if (accepted == true) ActionOutcome(true, "ok", verified = true)
                    else ActionOutcome(false, "operation_cancelled", "cancelled")
                } finally {
                    owned.close()
                }
            }
        }
        hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val stopped = executeHands(hands, gen = 1L, call = "f1-act-1", work = clickWork(id = 1, name = "Save"))
        assertNull("retired owner must block dispatchBoolean", dispatchResult.get())
        assertEquals("retired owner must invoke 0 callbacks", 0, callbacks.get())
        assertEquals("stopped", stopped.coreStatus())

        retireDuringAction = false
        dispatchResult.set(null)
        val done = executeHands(hands, gen = 2L, call = "f1-act-2", work = clickWork(id = 1, name = "Save"))
        assertEquals(true, dispatchResult.get())
        assertEquals(1, callbacks.get())
        assertEquals("done", done.coreStatus())
    }

    @Test
    fun finding1_typeTextRetireAfterEffectBeginPreventsDispatchAndStops() {
        val field = sampleEl(
            id = 2, role = "text_field", label = "Input", pkg = "com.target.app",
            focused = true, actions = setOf("click", "fill"),
        )
        val obs = sampleObs("com.target.app", "Workspace", listOf(field))
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val callbacks = AtomicInteger(0)
        val dispatchResult = AtomicReference<Boolean?>(null)
        lateinit var hands: AndroidHostHands
        var retireDuringType = true
        val platform = Round3Platform(obs).apply {
            onTypeText = { _, _, _ ->
                val owned = OwnedAccessibilityEffect.begin()
                try {
                    if (retireDuringType) hands.retire("user_spoke", retiredGen = 1L)
                    val accepted = owned.dispatchBoolean {
                        callbacks.incrementAndGet()
                        true
                    }
                    dispatchResult.set(accepted)
                    if (accepted == true) ActionOutcome(true, "ok", verified = true)
                    else ActionOutcome(false, "operation_cancelled", "cancelled")
                } finally {
                    owned.close()
                }
            }
        }
        hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val stopped = executeHands(hands, gen = 1L, call = "f1-type-1", work = typeWork("com.target.app", "hi"))
        assertNull("retired owner must block typeText dispatchBoolean", dispatchResult.get())
        assertEquals("retired owner must invoke 0 type callbacks", 0, callbacks.get())
        assertEquals("stopped", stopped.coreStatus())

        retireDuringType = false
        dispatchResult.set(null)
        val done = executeHands(hands, gen = 2L, call = "f1-type-2", work = typeWork("com.target.app", "hi"))
        assertEquals(true, dispatchResult.get())
        assertEquals(1, callbacks.get())
        assertEquals("done", done.coreStatus())
    }

    @Test
    fun finding1_scrollNodeRetireAfterEffectBeginPreventsDispatchAndStops() {
        val list = sampleEl(
            id = 3, role = "scroll_container", label = "Feed", pkg = "com.target.app",
            actions = setOf("scroll_forward"),
        )
        val obs = sampleObs("com.target.app", "Workspace", listOf(list))
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val callbacks = AtomicInteger(0)
        val dispatchResult = AtomicReference<Boolean?>(null)
        lateinit var hands: AndroidHostHands
        var retireDuringScroll = true
        val platform = Round3Platform(obs).apply {
            onScrollNode = { _, _ ->
                val owned = OwnedAccessibilityEffect.begin()
                try {
                    if (retireDuringScroll) hands.retire("user_spoke", retiredGen = 1L)
                    val accepted = owned.dispatchBoolean {
                        callbacks.incrementAndGet()
                        true
                    }
                    dispatchResult.set(accepted)
                    accepted == true
                } finally {
                    owned.close()
                }
            }
        }
        hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val scrollWork = stepsWork(
            planStep(buildJsonObject { put("kind", "scroll"); put("direction", "down"); put("notches", 1) }),
        )
        val stopped = executeHands(hands, gen = 1L, call = "f1-scr-1", work = scrollWork)
        assertNull("retired owner must block scrollNode dispatchBoolean", dispatchResult.get())
        assertEquals(0, callbacks.get())
        assertEquals("stopped", stopped.coreStatus())

        retireDuringScroll = false
        dispatchResult.set(null)
        val done = executeHands(hands, gen = 2L, call = "f1-scr-2", work = scrollWork)
        assertEquals(true, dispatchResult.get())
        assertEquals(1, callbacks.get())
        assertEquals("done", done.coreStatus())
    }

    @Test
    fun finding2_inputHoldPausesOpenOpenUrlAndSelectTabUntilRelease() {
        val obs = sampleObs("com.target.app", "Workspace", emptyList())
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val cases = listOf(
            Triple(
                "open_app",
                stepsWork(planStep(buildJsonObject { put("kind", "open"); put("what", "Target") })),
                { p: Round3Platform -> p.launchedApps.size },
            ),
            Triple(
                "open_url",
                buildJsonObject { put("kind", "open_url"); put("url", "https://example.org/page") },
                { p: Round3Platform -> p.openedUrls.size },
            ),
            Triple(
                "select_tab",
                stepsWork(planStep(buildJsonObject { put("kind", "select_tab"); put("tab", "Docs") })),
                { p: Round3Platform -> p.selectedTabs.size },
            ),
        )
        for ((index, spec) in cases.withIndex()) {
            val (label, work, count) = spec
            val platform = Round3Platform(obs)
            val hands = AndroidHostHands(eyes, platform)
            noteShown(hands, eyes)
            hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            val finished = CountDownLatch(1)
            val ans = AtomicReference<JsonObject?>(null)
            val worker = thread {
                ans.set(executeHands(hands, gen = index + 1L, call = "f2-$label", work = work))
                finished.countDown()
            }
            assertFalse("$label must stay paused while held", finished.await(150, TimeUnit.MILLISECONDS))
            assertEquals("$label must perform 0 dispatches while held", 0, count(platform))
            hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
            assertTrue("$label must finish after release", finished.await(2, TimeUnit.SECONDS))
            worker.join(1_000)
            assertEquals("$label status", "done", ans.get()!!.coreStatus())
            assertEquals("$label must dispatch exactly once after release", 1, count(platform))
        }
    }

    @Test
    fun finding2_retireWhileHeldAbortsWithZeroDispatches() {
        val obs = sampleObs("com.target.app", "Workspace", emptyList())
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val platform = Round3Platform(obs)
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })

        val finished = CountDownLatch(1)
        val ans = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ans.set(
                executeHands(
                    hands, gen = 1L, call = "f2-retire",
                    work = stepsWork(planStep(buildJsonObject { put("kind", "open"); put("what", "Target") })),
                ),
            )
            finished.countDown()
        }
        Thread.sleep(100)
        assertEquals(0, platform.launchedApps.size)
        hands.retire("user_spoke", retiredGen = 1L)
        assertTrue("retired held action must exit promptly", finished.await(2, TimeUnit.SECONDS))
        worker.join(1_000)
        assertEquals("stopped", ans.get()!!.coreStatus())
        assertEquals(0, platform.launchedApps.size)
    }

    @Test
    fun finding2_holdArrivingBetweenStepsPausesStep2UntilRelease() {
        val trigger = sampleEl(id = 1, role = "button", label = "Trigger", pkg = "com.target.app")
        val obs = sampleObs("com.target.app", "Workspace", listOf(trigger))
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val platform = Round3Platform(obs)
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val step1Done = CountDownLatch(1)
        platform.onActNode = { _, _ ->
            hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
            step1Done.countDown()
            ActionOutcome(true, "ok", verified = true)
        }
        val work = stepsWork(
            planStep(
                buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
                buildJsonObject { put("id", 1); put("name", "Trigger") },
            ),
            planStep(buildJsonObject { put("kind", "open"); put("what", "Target") }),
        )
        val finished = CountDownLatch(1)
        val ans = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ans.set(executeHands(hands, gen = 1L, call = "f2-between", work = work))
            finished.countDown()
        }
        assertTrue(step1Done.await(2, TimeUnit.SECONDS))
        assertFalse("step 2 must pause when hold arrives after step 1", finished.await(150, TimeUnit.MILLISECONDS))
        assertEquals(0, platform.launchedApps.size)
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(finished.await(2, TimeUnit.SECONDS))
        worker.join(1_000)
        assertEquals("done", ans.get()!!.coreStatus())
        assertEquals(1, platform.launchedApps.size)
    }

    @Test
    fun finding3_titleCollisionDoesNotAuthorizeWrongApp() {
        val installed = listOf("Sample App" to "com.target.app", "Sample" to "com.target.sample")
        val otherEditor = sampleEl(
            id = 10, role = "text_field", label = "Body", pkg = "com.other.viewer",
            focused = true, actions = setOf("click", "fill"), bounds = TargetBounds(10, 100, 500, 200),
        )
        val titleObs = sampleObs("com.other.viewer", "Document about Sample App", listOf(otherEditor), gen = 1L)
        val platform = Round3Platform(titleObs, installed)
        val eyes = AndroidHostEyes(FakeEyesPlatform(titleObs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val ans = executeHands(hands, gen = 1L, call = "f3-title", work = typeWork("Sample App", "secret"))
        assertEquals("problem", ans.coreStatus())
        assertTrue("title collision must send 0 text", platform.typedCalls.isEmpty())
    }

    @Test
    fun finding3_packageSuffixCollisionDoesNotAuthorizeWrongApp() {
        val installed = listOf("Sample App" to "com.target.app", "Sample" to "com.target.sample")
        val suffixEditor = sampleEl(
            id = 11, role = "text_field", label = "Body", pkg = "com.other.sample",
            focused = true, actions = setOf("click", "fill"), bounds = TargetBounds(10, 100, 500, 200),
        )
        val suffixObs = sampleObs("com.other.sample", "Workspace", listOf(suffixEditor), gen = 2L)
        val platform = Round3Platform(suffixObs, installed)
        val eyes = AndroidHostEyes(FakeEyesPlatform(suffixObs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val ans = executeHands(hands, gen = 1L, call = "f3-suffix", work = typeWork("sample", "secret"))
        assertEquals("problem", ans.coreStatus())
        assertTrue("package suffix collision must send 0 text", platform.typedCalls.isEmpty())
    }

    @Test
    fun finding3_unchangedFocusAfterClickRefusesTextDispatch() {
        val installed = listOf("Sample App" to "com.target.app")
        val ed1 = sampleEl(
            id = 1, role = "text_field", label = "Field One", pkg = "com.target.app",
            focused = true, actions = setOf("click", "fill"), bounds = TargetBounds(10, 100, 500, 200),
        )
        val ed2 = sampleEl(
            id = 2, role = "text_field", label = "Field Two", pkg = "com.target.app",
            focused = false, actions = setOf("click", "fill"), bounds = TargetBounds(10, 300, 500, 400),
        )
        val obs = sampleObs("com.target.app", "Editor", listOf(ed1, ed2), gen = 3L)
        val platform = Round3Platform(obs, installed)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val ans = executeHands(
            hands, gen = 1L, call = "f3-unchanged",
            work = typeWork("Sample App", "wrong-field", target = buildJsonObject { put("id", 2); put("name", "Field Two") }),
        )
        assertEquals("problem", ans.coreStatus())
        assertTrue("unchanged focus must send 0 text", platform.typedCalls.isEmpty())
    }

    @Test
    fun finding3_focusChangedAcrossHoldRefusesTextDispatch() {
        val installed = listOf("Sample App" to "com.target.app")
        val ed1 = sampleEl(
            id = 1, role = "text_field", label = "Field One", pkg = "com.target.app",
            focused = true, actions = setOf("click", "fill"), bounds = TargetBounds(10, 100, 500, 200),
        )
        val ed2 = sampleEl(
            id = 2, role = "text_field", label = "Field Two", pkg = "com.target.app",
            focused = false, actions = setOf("click", "fill"), bounds = TargetBounds(10, 300, 500, 400),
        )
        val ed1Obs = sampleObs("com.target.app", "Editor", listOf(ed1, ed2), gen = 3L)
        val ed2Obs = sampleObs("com.target.app", "Editor", listOf(ed1.copy(focused = false), ed2.copy(focused = true)), gen = 4L)
        val platform = Round3Platform(ed1Obs, installed)
        val eyes = AndroidHostEyes(FakeEyesPlatform(ed1Obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val heldDuringShift = CountDownLatch(1)
        platform.onActNode = { id, _ ->
            if (id == 2) {
                platform.observation = ed2Obs
                hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                heldDuringShift.countDown()
            }
            ActionOutcome(true, "ok", verified = true)
        }
        val done = CountDownLatch(1)
        val ans = AtomicReference<JsonObject?>(null)
        val worker = thread {
            ans.set(
                executeHands(
                    hands, gen = 1L, call = "f3-shift",
                    work = typeWork("Sample App", "shifted", target = buildJsonObject { put("id", 2); put("name", "Field Two") }),
                ),
            )
            done.countDown()
        }
        assertTrue(heldDuringShift.await(2, TimeUnit.SECONDS))
        Thread.sleep(60)
        platform.observation = ed1Obs
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(done.await(2, TimeUnit.SECONDS))
        worker.join(1_000)
        assertEquals("problem", ans.get()!!.coreStatus())
        assertTrue("focus shifted back during hold must send 0 text", platform.typedCalls.isEmpty())
    }

    @Test
    fun finding3_exactAppAndVerifiedTargetEditorSendsTextOnce() {
        val installed = listOf("Sample App" to "com.target.app")
        val ed1 = sampleEl(
            id = 1, role = "text_field", label = "Field One", pkg = "com.target.app",
            focused = true, actions = setOf("click", "fill"), bounds = TargetBounds(10, 100, 500, 200),
        )
        val ed2 = sampleEl(
            id = 2, role = "text_field", label = "Field Two", pkg = "com.target.app",
            focused = false, actions = setOf("click", "fill"), bounds = TargetBounds(10, 300, 500, 400),
        )
        val ed1Obs = sampleObs("com.target.app", "Editor", listOf(ed1, ed2), gen = 3L)
        val ed2Obs = sampleObs("com.target.app", "Editor", listOf(ed1.copy(focused = false), ed2.copy(focused = true)), gen = 4L)
        val platform = Round3Platform(ed1Obs, installed).apply {
            onActNode = { id, _ ->
                if (id == 2) observation = ed2Obs
                ActionOutcome(true, "ok", verified = true)
            }
        }
        val eyes = AndroidHostEyes(FakeEyesPlatform(ed1Obs))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val ans = executeHands(
            hands, gen = 1L, call = "f3-ok",
            work = typeWork("Sample App", "hello", target = buildJsonObject { put("id", 2); put("name", "Field Two") }),
        )
        assertEquals("done", ans.coreStatus())
        assertEquals(listOf("hello"), platform.typedCalls.map { it.first })
    }

    @Test
    fun finding1_directDispatchHelpersBlockRetiredOwnerAndAllowFreshOwner() {
        val retiredOwner = PhoneControlEffectOwner(PhoneControlOperationId(1L, 1L, "direct-retired"))
        val syncEffects = AtomicInteger(0)
        retiredOwner.requestCancellation()
        val syncCancelled = dispatchWithEffectOwner(
            owner = retiredOwner,
            cancelled = { "cancelled" },
            block = { syncEffects.incrementAndGet(); "ok" },
        )
        assertEquals("cancelled", syncCancelled)
        assertEquals(0, syncEffects.get())

        val freshOwner = PhoneControlEffectOwner(PhoneControlOperationId(2L, 1L, "direct-fresh"))
        val syncOk = dispatchWithEffectOwner(
            owner = freshOwner,
            cancelled = { "cancelled" },
            block = { syncEffects.incrementAndGet(); "ok" },
        )
        assertEquals("ok", syncOk)
        assertEquals(1, syncEffects.get())

        val asyncEffects = AtomicInteger(0)
        val asyncCancelled = kotlinx.coroutines.runBlocking(retiredOwner) {
            dispatchSuspendWithEffectOwner(
                owner = null,
                cancelled = { "cancelled" },
                block = { asyncEffects.incrementAndGet(); "ok" },
            )
        }
        assertEquals("cancelled", asyncCancelled)
        assertEquals(0, asyncEffects.get())

        val asyncOk = kotlinx.coroutines.runBlocking(freshOwner) {
            dispatchSuspendWithEffectOwner(
                owner = null,
                cancelled = { "cancelled" },
                block = { asyncEffects.incrementAndGet(); "ok" },
            )
        }
        assertEquals("ok", asyncOk)
        assertEquals(1, asyncEffects.get())
    }
}
