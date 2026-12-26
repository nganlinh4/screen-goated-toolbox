package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.INPUT_HELD_CODE
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Round 7 TDD regression tests for Android P1 Blocker #2:
 * missing first observation or missing foreground window must never allow
 * a held retry to switch editors/apps or dispatch an unbound mutation/key.
 */
class AndroidHostRound7RegressionTest {

    @Test
    fun round7_f2_absentFirstObserveThenHeldReplaceBlocksSamePackageAndCrossPackageSwitch() {
        val cases = listOf(
            "null_same_package_other_editor" to sameAppOtherEditorObs(),
            "null_cross_package" to otherAppObs(),
        )
        for ((name, switchedObs) in cases) {
            assertHeldReplaceBlocksSwitch(
                name = name,
                firstObs = null,
                switchedObs = switchedObs,
                callId = "r7-f2-rep-$name",
            )
        }
    }

    @Test
    fun round7_f2_absentForegroundWindowThenHeldReplaceBlocksEditorAndPackageSwitch() {
        val cases = listOf(
            "windowless_same_package_other_editor" to sameAppOtherEditorObs(),
            "windowless_cross_package" to otherAppObs(),
        )
        for ((name, switchedObs) in cases) {
            assertHeldReplaceBlocksSwitch(
                name = name,
                firstObs = windowlessObs(gen = 1L),
                switchedObs = switchedObs,
                callId = "r7-f2-rep-$name",
            )
        }
    }

    @Test
    fun round7_f2_absentObservationOrForegroundWindowNeverIssuesUnboundReplaceOrKey() {
        val absentCases = listOf(
            "null" to null,
            "windowless" to windowlessObs(gen = 1L),
        )
        val works = listOf(
            "replace" to replaceWork(null, "secret"),
            "type" to plainTypeWork("secret"),
            "key" to pressWork(null, "enter"),
        )
        for ((obsName, absentObs) in absentCases) {
            for ((workName, work) in works) {
                val label = "${obsName}_$workName"
                val platform = Round7Platform(absentObs)
                val eyes = AndroidHostEyes(FakeEyesPlatform(absentObs))
                val hands = AndroidHostHands(eyes, platform)
                val providerCalls = AtomicInteger(0)
                platform.onTypeText = { text, replace, surface, target ->
                    providerCalls.incrementAndGet()
                    platform.recordWrite(text, replace, surface, target)
                    ActionOutcome(true, "ok")
                }
                platform.onSendKeys = { keys, surface, target ->
                    providerCalls.incrementAndGet()
                    platform.recordKey(keys, surface, target)
                    ActionOutcome(true, "ok")
                }

                val ans = executeHands(hands, 1L, "r7-f2-unverified-$label", work)
                assertEquals("$label status", "problem", ans.coreStatus())
                assertTrue(
                    "$label code=${firstStepCode(ans)}",
                    firstStepCode(ans) in setOf(
                        "observation_unavailable",
                        "foreground_window_unavailable",
                        "focus_not_on_target",
                    ),
                )
                assertEquals("$label provider calls", 0, providerCalls.get())
                assertEquals("$label writes", 0, platform.typeWrites.size)
                assertEquals("$label keys", 0, platform.keySends.size)
            }
        }

        // Valid foreground window with no focused editor must also refuse untargeted replace.
        val noEditorObs = surfaceObs(APP_PKG, windowId = 1, title = "Workspace", elements = emptyList(), gen = 1L)
        val noEdPlatform = Round7Platform(noEditorObs)
        val noEdEyes = AndroidHostEyes(FakeEyesPlatform(noEditorObs))
        val noEdHands = AndroidHostHands(noEdEyes, noEdPlatform)
        noteShown(noEdHands, noEdEyes)
        val noEdAns = executeHands(noEdHands, 1L, "r7-f2-no-editor-rep", replaceWork(null, "secret"))
        assertEquals("no_editor status", "problem", noEdAns.coreStatus())
        assertEquals("no_editor code", "focus_not_on_target", firstStepCode(noEdAns))
        assertEquals("no_editor writes", 0, noEdPlatform.typeWrites.size)
    }

    @Test
    fun round7_f2_absentFirstObserveThenHeldKeyBlocksCrossPackageSwitch() {
        val cases = listOf(
            Triple("null_cross_package", null, otherAppObs()),
            Triple("null_same_pkg_other_editor", null, sameAppOtherEditorObs()),
            Triple("windowless_cross_package", windowlessObs(gen = 1L), otherAppObs()),
            Triple("windowless_other_window", windowlessObs(gen = 1L), otherWindowSamePkgObs()),
        )
        for ((name, firstObs, switchedObs) in cases) {
            val obsA = editorAObs()
            val platform = Round7Platform(obsA)
            val eyes = AndroidHostEyes(FakeEyesPlatform(obsA))
            val hands = AndroidHostHands(eyes, platform)
            noteShown(hands, eyes)

            val obsCalls = AtomicInteger(0)
            val held = CountDownLatch(1)
            val attempt = AtomicInteger(0)
            val firstTarget = AtomicReference<String?>(null)
            val firstPackage = AtomicReference<String?>(null)
            platform.onObserve = {
                if (obsCalls.incrementAndGet() == 1) firstObs else platform.observation
            }
            platform.onSendKeys = { keys, surface, target ->
                if (attempt.incrementAndGet() == 1) {
                    firstPackage.set(surface?.packageName)
                    firstTarget.set(target?.nodeOrDocumentIdentity)
                    hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                    platform.observation = switchedObs
                    held.countDown()
                    ActionOutcome(false, INPUT_HELD_CODE, "held", false, HandsEffectCertainty.PROVEN_NO_EFFECT)
                } else {
                    platform.recordKey(keys, surface, target)
                    ActionOutcome(true, "ok")
                }
            }

            val ans = runAcrossHold(
                hands,
                platform,
                held,
                switchedObs,
                "r7-f2-key-$name",
                pressWork(null, "enter"),
                name,
            )
            assertEquals("$name status", "problem", ans.coreStatus())
            assertTrue(
                "$name code=${firstStepCode(ans)}",
                firstStepCode(ans) in setOf("focus_not_on_target", "wrong_foreground_app"),
            )
            assertEquals("$name first attempt package", APP_PKG, firstPackage.get())
            assertEquals("$name first attempt target", "1:1", firstTarget.get())
            assertEquals("$name key dispatches", 0, platform.keySends.size)
        }
    }

    @Test
    fun round7_f2_absentFirstObserveFollowedByStableRecipientSucceedsOnceAfterHold() {
        val firstObsCases = listOf(
            "null" to null,
            "windowless" to windowlessObs(gen = 1L),
        )
        for ((obsName, firstObs) in firstObsCases) {
            val obsA = editorAObs()

            // Untargeted replace control
            val pRep = Round7Platform(obsA)
            val eRep = AndroidHostEyes(FakeEyesPlatform(obsA))
            val hRep = AndroidHostHands(eRep, pRep)
            noteShown(hRep, eRep)
            val repObsCalls = AtomicInteger(0)
            val repHeld = CountDownLatch(1)
            val repAttempt = AtomicInteger(0)
            pRep.onObserve = { if (repObsCalls.incrementAndGet() == 1) firstObs else obsA }
            pRep.onTypeText = { text, replace, surface, target ->
                if (repAttempt.incrementAndGet() == 1) {
                    hRep.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                    repHeld.countDown()
                    ActionOutcome(false, INPUT_HELD_CODE, "held", false, HandsEffectCertainty.PROVEN_NO_EFFECT)
                } else {
                    pRep.recordWrite(text, replace, surface, target)
                    ActionOutcome(true, "ok")
                }
            }
            val repAns = runAcrossHold(
                hRep, pRep, repHeld, obsA, "r7-f2-stable-rep-$obsName", replaceWork(null, "kept"), "stable-rep-$obsName",
            )
            assertEquals("stable-rep-$obsName status", "done", repAns.coreStatus())
            assertEquals("stable-rep-$obsName writes", 1, pRep.typeWrites.size)
            assertEquals(APP_PKG, pRep.typeWrites[0].expectedSurface?.packageName)
            assertEquals("1:1", pRep.typeWrites[0].expectedTarget?.nodeOrDocumentIdentity)

            // Untargeted key control
            val pKey = Round7Platform(obsA)
            val eKey = AndroidHostEyes(FakeEyesPlatform(obsA))
            val hKey = AndroidHostHands(eKey, pKey)
            noteShown(hKey, eKey)
            val keyObsCalls = AtomicInteger(0)
            val keyHeld = CountDownLatch(1)
            val keyAttempt = AtomicInteger(0)
            pKey.onObserve = { if (keyObsCalls.incrementAndGet() == 1) firstObs else obsA }
            pKey.onSendKeys = { keys, surface, target ->
                if (keyAttempt.incrementAndGet() == 1) {
                    hKey.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                    keyHeld.countDown()
                    ActionOutcome(false, INPUT_HELD_CODE, "held", false, HandsEffectCertainty.PROVEN_NO_EFFECT)
                } else {
                    pKey.recordKey(keys, surface, target)
                    ActionOutcome(true, "ok")
                }
            }
            val keyAns = runAcrossHold(
                hKey, pKey, keyHeld, obsA, "r7-f2-stable-key-$obsName", pressWork(null, "enter"), "stable-key-$obsName",
            )
            assertEquals("stable-key-$obsName status", "done", keyAns.coreStatus())
            assertEquals("stable-key-$obsName keys", 1, pKey.keySends.size)
            assertEquals(APP_PKG, pKey.keySends[0].expectedSurface?.packageName)
            assertEquals("1:1", pKey.keySends[0].expectedTarget?.nodeOrDocumentIdentity)
        }
    }

    @Test
    fun round7_f2_validFirstObservationStillBlocksPackageAndEditorChanges() {
        val cases = listOf(
            "valid_same_package_other_editor" to sameAppOtherEditorObs(),
            "valid_cross_package" to otherAppObs(),
        )
        for ((name, switchedObs) in cases) {
            assertHeldReplaceBlocksSwitch(
                name = name,
                firstObs = editorAObs(),
                switchedObs = switchedObs,
                callId = "r7-f2-valid-rep-$name",
            )

            val obsA = editorAObs()
            val platform = Round7Platform(obsA)
            val eyes = AndroidHostEyes(FakeEyesPlatform(obsA))
            val hands = AndroidHostHands(eyes, platform)
            noteShown(hands, eyes)
            val held = CountDownLatch(1)
            val attempt = AtomicInteger(0)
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
            val keyAns = runAcrossHold(
                hands, platform, held, switchedObs, "r7-f2-valid-key-$name", pressWork(null, "enter"), "key-$name",
            )
            assertEquals("key-$name status", "problem", keyAns.coreStatus())
            assertTrue(firstStepCode(keyAns) in setOf("focus_not_on_target", "wrong_foreground_app"))
            assertEquals("key-$name dispatches", 0, platform.keySends.size)
        }
    }

    private fun assertHeldReplaceBlocksSwitch(
        name: String,
        firstObs: AccessibilityObservation?,
        switchedObs: AccessibilityObservation,
        callId: String,
    ) {
        val obsA = editorAObs()
        val platform = Round7Platform(obsA)
        val eyes = AndroidHostEyes(FakeEyesPlatform(obsA))
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)

        val obsCalls = AtomicInteger(0)
        val held = CountDownLatch(1)
        val attempt = AtomicInteger(0)
        val firstPackage = AtomicReference<String?>(null)
        val firstTarget = AtomicReference<String?>(null)
        platform.onObserve = {
            if (obsCalls.incrementAndGet() == 1) firstObs else platform.observation
        }
        platform.onTypeText = { text, replace, surface, target ->
            if (attempt.incrementAndGet() == 1) {
                firstPackage.set(surface?.packageName)
                firstTarget.set(target?.nodeOrDocumentIdentity)
                hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
                platform.observation = switchedObs
                held.countDown()
                ActionOutcome(false, INPUT_HELD_CODE, "held", false, HandsEffectCertainty.PROVEN_NO_EFFECT)
            } else {
                platform.recordWrite(text, replace, surface, target)
                ActionOutcome(true, "ok")
            }
        }

        val ans = runAcrossHold(hands, platform, held, switchedObs, callId, replaceWork(null, "secret"), name)
        assertEquals("$name status", "problem", ans.coreStatus())
        assertTrue(
            "$name code=${firstStepCode(ans)}",
            firstStepCode(ans) in setOf("focus_not_on_target", "wrong_foreground_app"),
        )
        assertEquals("$name first attempt package", APP_PKG, firstPackage.get())
        assertEquals("$name first attempt target", "1:1", firstTarget.get())
        assertEquals("$name writes", 0, platform.typeWrites.size)
    }

    private fun editorAObs(): AccessibilityObservation {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = true, bounds = TargetBounds(10, 10, 400, 160))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = false, bounds = TargetBounds(10, 300, 400, 460))
        return sampleObs(APP_PKG, "Workspace", listOf(ed1, ed2), gen = 1L)
    }

    private fun sameAppOtherEditorObs(): AccessibilityObservation {
        val ed1 = editorEl(id = 1, label = "Editor A", focused = false, bounds = TargetBounds(10, 10, 400, 160))
        val ed2 = editorEl(id = 2, label = "Editor B", focused = true, bounds = TargetBounds(10, 300, 400, 460))
        return sampleObs(APP_PKG, "Workspace", listOf(ed1, ed2), gen = 2L)
    }

    private fun otherAppObs(): AccessibilityObservation = surfaceObs(
        pkg = OTHER_PKG,
        windowId = 2,
        title = "Other App",
        elements = listOf(otherSurfaceEditor(2, OTHER_PKG, 2L, "Other Body", TargetBounds(10, 10, 400, 160))),
        gen = 2L,
    )

    private fun otherWindowSamePkgObs(): AccessibilityObservation = surfaceObs(
        pkg = APP_PKG,
        windowId = 2,
        title = "Modal Window",
        elements = listOf(otherSurfaceEditor(2, APP_PKG, 2L, "Modal Body", TargetBounds(10, 10, 400, 160))),
        gen = 2L,
    )

    private fun windowlessObs(gen: Long) = AccessibilityObservation(
        generation = gen,
        observedAtMs = 100L + gen,
        displayRotation = 0,
        densityDpi = 420,
        windows = emptyList(),
        elements = emptyList(),
        truncated = false,
    )

    private fun plainTypeWork(text: String) = buildJsonObject {
        put("kind", "steps")
        put("plan", buildJsonObject {
            put("steps", buildJsonArray {
                add(planStep(buildJsonObject { put("kind", "type"); put("text", text); put("replace", false) }))
            })
        })
    }

    private fun runAcrossHold(
        hands: AndroidHostHands,
        platform: Round7Platform,
        held: CountDownLatch,
        switchedObs: AccessibilityObservation,
        call: String,
        work: JsonObject,
        label: String,
    ): JsonObject {
        val done = CountDownLatch(1)
        val ansRef = AtomicReference<JsonObject?>(null)
        val worker = kotlin.concurrent.thread {
            ansRef.set(executeHands(hands, gen = 1L, call = call, work = work))
            done.countDown()
        }
        assertTrue("$label did not enter hold", held.await(2, java.util.concurrent.TimeUnit.SECONDS))
        Thread.sleep(60)
        platform.observation = switchedObs
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue("$label did not finish after release", done.await(2, java.util.concurrent.TimeUnit.SECONDS))
        worker.join(1_000)
        return ansRef.get()!!
    }

    private class Round7Platform(
        var observation: AccessibilityObservation?,
    ) : HandsPlatform by FakeHandsPlatform(observation = observation) {
        val typeWrites = mutableListOf<TypeWriteRecord>()
        val keySends = mutableListOf<KeySendRecord>()
        var onObserve: (suspend () -> AccessibilityObservation?)? = null
        var onTypeText: (suspend (String, Boolean, AndroidSurfaceIdentity?, PhoneControlTargetIdentity?) -> ActionOutcome)? = null
        var onSendKeys: (suspend (String, AndroidSurfaceIdentity?, PhoneControlTargetIdentity?) -> ActionOutcome)? = null

        fun recordWrite(
            text: String,
            replace: Boolean,
            surface: AndroidSurfaceIdentity?,
            target: PhoneControlTargetIdentity?,
        ) {
            synchronized(typeWrites) {
                typeWrites += TypeWriteRecord(text, replace, surface, target)
            }
        }

        fun recordKey(
            keys: String,
            surface: AndroidSurfaceIdentity?,
            target: PhoneControlTargetIdentity? = null,
        ) {
            synchronized(keySends) {
                keySends += KeySendRecord(keys, surface, target)
            }
        }

        override fun listApps(): List<Pair<String, String>> = listOf(
            "Example App" to APP_PKG,
            "Other App" to OTHER_PKG,
        )

        override suspend fun observe(): AccessibilityObservation? {
            val handler = onObserve
            return if (handler != null) handler() else observation
        }

        override suspend fun typeText(
            text: String,
            replace: Boolean,
            expectedSurface: AndroidSurfaceIdentity?,
        ): ActionOutcome = typeText(text, replace, expectedSurface, expectedTarget = null)

        override suspend fun typeText(
            text: String,
            replace: Boolean,
            expectedSurface: AndroidSurfaceIdentity?,
            expectedTarget: PhoneControlTargetIdentity?,
        ): ActionOutcome = onTypeText?.invoke(text, replace, expectedSurface, expectedTarget)
            ?: run {
                recordWrite(text, replace, expectedSurface, expectedTarget)
                ActionOutcome(true, "ok")
            }

        override suspend fun sendKeys(
            keys: String,
            durationMs: Long,
            expectedSurface: AndroidSurfaceIdentity?,
        ): ActionOutcome = sendKeys(keys, durationMs, expectedSurface, expectedTarget = null)

        override suspend fun sendKeys(
            keys: String,
            durationMs: Long,
            expectedSurface: AndroidSurfaceIdentity?,
            expectedTarget: PhoneControlTargetIdentity?,
        ): ActionOutcome = onSendKeys?.invoke(keys, expectedSurface, expectedTarget)
            ?: run {
                recordKey(keys, expectedSurface, expectedTarget)
                ActionOutcome(true, "ok")
            }
    }

    private companion object {
        const val APP_PKG = ROUND5_APP_PKG
        const val OTHER_PKG = ROUND5_OTHER_PKG
    }
}
