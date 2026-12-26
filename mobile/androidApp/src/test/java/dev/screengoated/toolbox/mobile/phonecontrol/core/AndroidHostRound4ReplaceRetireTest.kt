package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTargetAuthority
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTextOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTextTarget
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.FullSelectionStatus
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.REPLACEMENT_NOT_VERIFIED_CODE
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.REPLACE_REJECTED_CODE
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.canFallbackReplaceWithSelection
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.establishFullSelection
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.expectedAfterReplacement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.replaceRejected
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.replaceSelectionUnverified
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.textEditOutcomeCode
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidHostRound4ReplaceRetireTest {

    // --- Finding #5 (P1): Whole-field replacement semantics ---

    @Test
    fun round4_f5_rejectedFillWithCollapsedCaretNeverInsertsIntoExistingText() = runBlocking {
        assertFalse(canFallbackReplaceWithSelection("old", 3, 3))
        assertFalse(canFallbackReplaceWithSelection("old", 0, 0))
        assertFalse(canFallbackReplaceWithSelection(null, 0, 0))
        assertEquals("new", expectedAfterReplacement("old", "new", 3, 3, replaceAll = true))
        assertEquals("new", expectedAfterReplacement(null, "new", 3, 3, replaceAll = true))
        assertEquals("", expectedAfterReplacement("old", "", 3, 3, replaceAll = true))

        assertEquals(
            FullSelectionStatus.UNREADABLE_TEXT,
            establishFullSelection(null, 0, 0, true, { _, _ -> error("must not select") }, { null }),
        )
        assertEquals(
            FullSelectionStatus.SELECTION_NOT_ESTABLISHED,
            establishFullSelection("old", 3, 3, false, { _, _ -> error("must not select") }, { null }),
        )
        assertEquals(
            FullSelectionStatus.SELECTION_NOT_ESTABLISHED,
            establishFullSelection("old", 3, 3, true, { _, _ -> false }, { error("must not reread") }),
        )
        assertEquals(
            FullSelectionStatus.ACCEPTED_UNVERIFIED,
            establishFullSelection("old", 3, 3, true, { _, _ -> true }, { Triple("old", 3, 3) }),
        )
        assertEquals(
            FullSelectionStatus.ACCEPTED_UNVERIFIED,
            establishFullSelection("old", 3, 3, true, { _, _ -> true }, { Triple("changed", 0, 7) }),
        )
        assertEquals(
            FullSelectionStatus.ACCEPTED_UNVERIFIED,
            establishFullSelection("old", 3, 3, true, { _, _ -> true }, { null }),
        )

        var writes = 0
        val outcome = executeAndroidTextEntry(
            text = "new",
            replace = true,
            expectedSurface = null,
            expectedTarget = sampleTarget.identity,
            focusedTextTarget = { AccessibilityProviderResult.Success(sampleTarget) },
            fillTarget = { _, _ ->
                AccessibilityProviderResult.Success(
                    AccessibilityActionOutcome("action_rejected", 1L, EffectCertainty.PROVEN_NO_EFFECT, false, false),
                )
            },
            typeTextTarget = { _, replacement, replaceAll ->
                assertTrue(replaceAll)
                val status = establishFullSelection("old", 3, 3, false, { _, _ -> false }, { null })
                assertEquals(FullSelectionStatus.SELECTION_NOT_ESTABLISHED, status)
                // No write occurs because full selection was not established.
                replaceRejected("Full selection unavailable.")
            },
            isCancelled = { false },
        )
        assertEquals(0, writes)
        assertFalse(outcome.ok)
        assertEquals(REPLACE_REJECTED_CODE, outcome.code)
        assertEquals(HandsEffectCertainty.PROVEN_NO_EFFECT, outcome.certainty)

        // End-to-end host report preserves replace_rejected as a problem.
        val editor = sampleEditor(id = 10, pkg = "com.example.app", focused = true)
        val obs = sampleObservation("com.example.app", "Editor", listOf(editor))
        val platform = FakeHandsPlatform(observation = obs)
        platform.onTypeText = { _, replace, _ ->
            if (replace) ActionOutcome(false, REPLACE_REJECTED_CODE, "rejected", false, HandsEffectCertainty.PROVEN_NO_EFFECT)
            else { writes++; ActionOutcome(true, "ok") }
        }
        val hands = AndroidHostHands(AndroidHostEyes(FakeEyesPlatform(observation = obs)), platform)
        val ans = hands.handleCall("hands.execute", typeReq("com.example.app", "new", replace = true))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", ans["status"]!!.jsonPrimitive.content)
        assertEquals(REPLACE_REJECTED_CODE, ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertEquals(0, writes)
    }

    @Test
    fun round4_f5_rejectedFillWithPartialSelectionNeverPartiallyInserts() = runBlocking {
        assertFalse(canFallbackReplaceWithSelection("old", 1, 2))
        assertFalse(canFallbackReplaceWithSelection("old", 2, 1))
        assertEquals("new", expectedAfterReplacement("old", "new", 1, 2, replaceAll = true))

        var textWrites = 0
        val outcome = executeAndroidTextEntry(
            text = "new",
            replace = true,
            expectedSurface = null,
            expectedTarget = sampleTarget.identity,
            focusedTextTarget = { AccessibilityProviderResult.Success(sampleTarget) },
            fillTarget = { _, _ ->
                AccessibilityProviderResult.Success(
                    AccessibilityActionOutcome("action_rejected", 1L, EffectCertainty.PROVEN_NO_EFFECT, false, false),
                )
            },
            typeTextTarget = { _, _, replaceAll ->
                assertTrue(replaceAll)
                val status = establishFullSelection(
                    beforeText = "old",
                    selectionStart = 1,
                    selectionEnd = 2,
                    supportsSetSelection = true,
                    applySetSelection = { start, end ->
                        assertEquals(0, start)
                        assertEquals(3, end)
                        true
                    },
                    rereadSelection = { Triple("old", 1, 2) },
                )
                if (status == FullSelectionStatus.ACCEPTED_UNVERIFIED) {
                    replaceSelectionUnverified("Partial selection remained after accepted selection action.")
                } else if (status != FullSelectionStatus.ALREADY_FULL && status != FullSelectionStatus.ESTABLISHED_BY_ACTION) {
                    replaceRejected("Partial selection remained.")
                } else {
                    textWrites++
                    AccessibilityProviderResult.Success(
                        AccessibilityTextOutcome("ok", "accessibility_input_method", 1L, EffectCertainty.VERIFIED, true, true),
                    )
                }
            },
            isCancelled = { false },
        )
        assertEquals(0, textWrites)
        assertFalse(outcome.ok)
        assertEquals(REPLACE_REJECTED_CODE, outcome.code)
        assertEquals(HandsEffectCertainty.UNCERTAIN, outcome.certainty)
    }

    @Test
    fun round4_f5_rejectedFillWithVerifiedFullSelectionReplacesCleanly() = runBlocking {
        assertTrue(canFallbackReplaceWithSelection("old", 0, 3))
        assertTrue(canFallbackReplaceWithSelection("old", 3, 0))
        assertTrue(canFallbackReplaceWithSelection("", 0, 0))
        assertTrue(canFallbackReplaceWithSelection("", -1, -1))
        assertFalse(canFallbackReplaceWithSelection("", 1, 1))
        assertFalse(canFallbackReplaceWithSelection("old", -1, 3))
        assertFalse(canFallbackReplaceWithSelection("old", 0, 4))

        // Already-selected full range replaces cleanly and verifies exact "new".
        var writes = 0
        val alreadyFull = executeAndroidTextEntry(
            text = "new",
            replace = true,
            expectedSurface = null,
            expectedTarget = sampleTarget.identity,
            focusedTextTarget = { AccessibilityProviderResult.Success(sampleTarget) },
            fillTarget = { _, _ ->
                AccessibilityProviderResult.Success(
                    AccessibilityActionOutcome("action_rejected", 1L, EffectCertainty.PROVEN_NO_EFFECT, false, false),
                )
            },
            typeTextTarget = { _, replacement, replaceAll ->
                assertTrue(replaceAll)
                assertTrue(canFallbackReplaceWithSelection("old", 0, 3))
                writes++
                val expected = expectedAfterReplacement("old", replacement, 0, 3, replaceAll)
                assertEquals("new", expected)
                val verified = "new" == expected
                val code = textEditOutcomeCode(replaceAll, verified)
                AccessibilityProviderResult.Success(
                    AccessibilityTextOutcome(code, "accessibility_input_method", 1L, EffectCertainty.VERIFIED, true, true),
                )
            },
            isCancelled = { false },
        )
        assertEquals(1, writes)
        assertTrue(alreadyFull.ok)
        assertTrue(alreadyFull.verified)
        assertEquals("ok", alreadyFull.code)

        // Verified ACTION_SET_SELECTION establishes (0..3) on the same node, then replaces cleanly.
        val established = establishFullSelection(
            beforeText = "old",
            selectionStart = 3,
            selectionEnd = 3,
            supportsSetSelection = true,
            applySetSelection = { start, end -> start == 0 && end == 3 },
            rereadSelection = { Triple("old", 0, 3) },
        )
        assertEquals(FullSelectionStatus.ESTABLISHED_BY_ACTION, established)

        // Post-write field reading "oldnew" must FAIL replacement verification (never report ok).
        val expected = expectedAfterReplacement("old", "new", 0, 3, replaceAll = true)
        assertEquals("new", expected)
        assertEquals(REPLACEMENT_NOT_VERIFIED_CODE, textEditOutcomeCode(replaceAll = true, verified = ("oldnew" == expected)))
        assertEquals("ok", textEditOutcomeCode(replaceAll = true, verified = ("new" == expected)))
    }

    @Test
    fun round4_f5_uncertainFillNeverIssuesFallbackWrite() = runBlocking {
        val nonRetryableFills = listOf<AccessibilityProviderResult<AccessibilityActionOutcome>>(
            AccessibilityProviderResult.Success(
                AccessibilityActionOutcome("postcondition_not_verified", 1L, EffectCertainty.MAY_HAVE_OCCURRED, true, true),
            ),
            AccessibilityProviderResult.Success(
                AccessibilityActionOutcome("action_rejected", 1L, EffectCertainty.MAY_HAVE_OCCURRED, true, true),
            ),
            AccessibilityProviderResult.Failure(
                "postcondition_unavailable", "unreadable", true, true, EffectCertainty.MAY_HAVE_OCCURRED,
            ),
            AccessibilityProviderResult.Failure(
                "provider_failed", "error", true, true, EffectCertainty.UNKNOWN,
            ),
            AccessibilityProviderResult.Failure(
                "stale_target", "stale", true, true, EffectCertainty.PROVEN_NO_EFFECT,
            ),
            AccessibilityProviderResult.Failure(
                "password_field_blocked", "blocked", false, false, EffectCertainty.PROVEN_NO_EFFECT,
            ),
            AccessibilityProviderResult.Failure(
                "operation_cancelled", "cancelled", false, false, EffectCertainty.PROVEN_NO_EFFECT,
            ),
        )
        for (fillResult in nonRetryableFills) {
            var fallbackCalls = 0
            val outcome = executeAndroidTextEntry(
                text = "new",
                replace = true,
                expectedSurface = null,
                expectedTarget = sampleTarget.identity,
                focusedTextTarget = { AccessibilityProviderResult.Success(sampleTarget) },
                fillTarget = { _, _ -> fillResult },
                typeTextTarget = { _, _, _ ->
                    fallbackCalls++
                    AccessibilityProviderResult.Success(
                        AccessibilityTextOutcome("ok", "accessibility_input_method", 1L, EffectCertainty.VERIFIED, true, true),
                    )
                },
                isCancelled = { false },
            )
            assertEquals("Zero fallback writes expected for $fillResult", 0, fallbackCalls)
            assertFalse("Non-ok outcome expected for $fillResult", outcome.ok)
        }

        // Cancellation between rejected FILL and fallback emits zero fallback writes.
        var cancelledFallback = 0
        var cancelled = false
        val cancelledOutcome = executeAndroidTextEntry(
            text = "new",
            replace = true,
            expectedSurface = null,
            expectedTarget = sampleTarget.identity,
            focusedTextTarget = { AccessibilityProviderResult.Success(sampleTarget) },
            fillTarget = { _, _ ->
                cancelled = true
                AccessibilityProviderResult.Success(
                    AccessibilityActionOutcome("action_rejected", 1L, EffectCertainty.PROVEN_NO_EFFECT, false, false),
                )
            },
            typeTextTarget = { _, _, _ ->
                cancelledFallback++
                AccessibilityProviderResult.Success(
                    AccessibilityTextOutcome("ok", "accessibility_input_method", 1L, EffectCertainty.VERIFIED, true, true),
                )
            },
            isCancelled = { cancelled },
        )
        assertEquals(0, cancelledFallback)
        assertEquals("operation_cancelled", cancelledOutcome.code)

        // Protected target and mismatched expectedTarget emit zero fill and fallback writes.
        var fillCalls = 0
        var typeCalls = 0
        val protectedOutcome = executeAndroidTextEntry(
            text = "secret",
            replace = true,
            expectedSurface = null,
            expectedTarget = null,
            focusedTextTarget = { AccessibilityProviderResult.Success(sampleTarget.copy(isProtected = true)) },
            fillTarget = { _, _ -> fillCalls++; error("must not fill") },
            typeTextTarget = { _, _, _ -> typeCalls++; error("must not type") },
            isCancelled = { false },
        )
        assertEquals("password_field_blocked", protectedOutcome.code)
        val mismatchOutcome = executeAndroidTextEntry(
            text = "new",
            replace = true,
            expectedSurface = null,
            expectedTarget = sampleTarget.identity.copy(nodeOrDocumentIdentity = "1:99"),
            focusedTextTarget = { AccessibilityProviderResult.Success(sampleTarget) },
            fillTarget = { _, _ -> fillCalls++; error("must not fill") },
            typeTextTarget = { _, _, _ -> typeCalls++; error("must not type") },
            isCancelled = { false },
        )
        assertEquals("focus_not_on_target", mismatchOutcome.code)
        assertEquals(0, fillCalls)
        assertEquals(0, typeCalls)
    }

    @Test
    fun round4_f5_ordinaryInsertionRetainedAcrossCollapsedPartialAndFullSelection() = runBlocking {
        assertEquals("oldnew", expectedAfterReplacement("old", "new", 3, 3, replaceAll = false))
        assertEquals("onewd", expectedAfterReplacement("old", "new", 1, 2, replaceAll = false))
        assertEquals("new", expectedAfterReplacement("old", "new", 0, 3, replaceAll = false))
        assertNull(expectedAfterReplacement(null, "new", 0, 0, replaceAll = false))
        assertNull(expectedAfterReplacement("old", "new", 0, 4, replaceAll = false))
        assertEquals("ok", textEditOutcomeCode(replaceAll = false, verified = false))
        assertEquals("ok", textEditOutcomeCode(replaceAll = false, verified = true))

        var fillCalls = 0
        var seenReplaceAll: Boolean? = null
        val outcome = executeAndroidTextEntry(
            text = "new",
            replace = false,
            expectedSurface = null,
            expectedTarget = sampleTarget.identity,
            focusedTextTarget = { AccessibilityProviderResult.Success(sampleTarget) },
            fillTarget = { _, _ -> fillCalls++; error("must not call FILL when replace=false") },
            typeTextTarget = { _, _, replaceAll ->
                seenReplaceAll = replaceAll
                AccessibilityProviderResult.Success(
                    AccessibilityTextOutcome("ok", "accessibility_input_method", 1L, EffectCertainty.VERIFIED, true, true),
                )
            },
            isCancelled = { false },
        )
        assertEquals(0, fillCalls)
        assertEquals(false, seenReplaceAll)
        assertTrue(outcome.ok)
    }

    // --- Finding #8 (P2): Stale/duplicate retirement never restores takeover reason ---

    @Test
    fun round4_f8_staleAndDuplicateRetireAfterTaskBoundaryNeverRestoreTakeoverReason() {
        val obs = sampleObservation("com.example.app", "Editor", emptyList())
        val platform = FakeHandsPlatform(observation = obs)
        val hands = AndroidHostHands(AndroidHostEyes(changingEyesPlatform(obs)), platform)

        hands.handleCall("hands.retire", retireReq("user_spoke", 1))
        assertEquals("user_spoke", takenOverReason(hands))

        hands.handleCall("hands.begin_task", JsonObject(emptyMap()))
        assertNull(takenOverReason(hands))

        val gen2 = hands.handleCall("hands.execute", waitReq("c-gen2", 2, seconds = 1))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("done", gen2["status"]!!.jsonPrimitive.content)
        assertNull(takenOverReason(hands))

        // Equal duplicate of already-retired generation 1 must NOT restore takeover reason.
        hands.handleCall("hands.retire", retireReq("user_spoke", 1))
        assertNull(takenOverReason(hands))

        // Delayed older generation 0 must NOT restore takeover reason.
        hands.handleCall("hands.retire", retireReq("user_spoke", 0))
        assertNull(takenOverReason(hands))
    }

    @Test
    fun round4_f8_currentRetirementAndExplicitLocalStopStillCancelAndReportReason() {
        val obs = sampleObservation("com.example.app", "Editor", emptyList())
        val platform = FakeHandsPlatform(observation = obs)
        val hands = AndroidHostHands(AndroidHostEyes(changingEyesPlatform(obs)), platform)

        hands.handleCall("hands.retire", retireReq("user_spoke", 1))
        hands.handleCall("hands.begin_task", JsonObject(emptyMap()))

        val started = CountDownLatch(1)
        val finished = CountDownLatch(1)
        val gen2Result = AtomicReference<JsonObject?>(null)
        val worker = thread {
            started.countDown()
            gen2Result.set(hands.handleCall("hands.execute", waitReq("c-gen2", 2, seconds = 2)).jsonObject)
            finished.countDown()
        }
        assertTrue(started.await(1, TimeUnit.SECONDS))
        Thread.sleep(60)
        hands.handleCall("hands.retire", retireReq("user_spoke", 2))
        assertTrue(finished.await(3, TimeUnit.SECONDS))
        worker.join(1_000)
        assertEquals("stopped", gen2Result.get()!!["answer"]!!.jsonObject["status"]!!.jsonPrimitive.content)
        assertEquals("user_spoke", takenOverReason(hands))

        hands.handleCall("hands.begin_task", JsonObject(emptyMap()))
        assertNull(takenOverReason(hands))

        val stopStarted = CountDownLatch(1)
        val stopFinished = CountDownLatch(1)
        val gen3Result = AtomicReference<JsonObject?>(null)
        val stopWorker = thread {
            stopStarted.countDown()
            gen3Result.set(hands.handleCall("hands.execute", waitReq("c-gen3", 3, seconds = 2)).jsonObject)
            stopFinished.countDown()
        }
        assertTrue(stopStarted.await(1, TimeUnit.SECONDS))
        Thread.sleep(60)
        hands.handleCall("hands.retire", retireReq("pressed_stop", null))
        assertTrue(stopFinished.await(3, TimeUnit.SECONDS))
        stopWorker.join(1_000)
        assertEquals("stopped", gen3Result.get()!!["answer"]!!.jsonObject["status"]!!.jsonPrimitive.content)
        assertEquals("pressed_stop", takenOverReason(hands))
    }

    private fun changingEyesPlatform(obs: AccessibilityObservation): FakeEyesPlatform {
        var frameCalls = 0
        return FakeEyesPlatform(
            observation = obs,
            onCapture = {
                val rev = if (++frameCalls >= 3) 2L else 1L
                val fill = if (rev == 2L) 120.toByte() else 0.toByte()
                EyesCapturedFrame(
                    CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1),
                    byteArrayOf(1, 2, rev.toByte()),
                    ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { fill },
                    visualRevision = rev,
                )
            },
        )
    }

    private fun takenOverReason(hands: AndroidHostHands): String? =
        hands.handleCall("hands.taken_over", JsonObject(emptyMap()))
            .jsonObject["reason"]?.jsonPrimitive?.contentOrNull

    private fun retireReq(reason: String, generation: Int?) = buildJsonObject {
        put("reason", reason)
        if (generation != null) put("generation", generation)
    }

    private fun typeReq(app: String, text: String, replace: Boolean) = buildJsonObject {
        put("call", "t-r4"); put("tool", "act")
        put("work", buildJsonObject {
            put("kind", "steps")
            put("plan", buildJsonObject {
                put("app", app)
                put("steps", buildJsonArray {
                    add(buildJsonObject {
                        put("action", buildJsonObject { put("kind", "type"); put("text", text); put("replace", replace) })
                        put("target", JsonObject(emptyMap()))
                        put("optional", false)
                    })
                })
            })
        })
    }

    private fun waitReq(call: String, generation: Int, seconds: Int = 1) = buildJsonObject {
        put("generation", generation)
        put("call", call)
        put("tool", "act")
        put("work", buildJsonObject {
            put("kind", "steps")
            put("plan", buildJsonObject {
                put("steps", buildJsonArray {
                    add(buildJsonObject {
                        put("action", buildJsonObject { put("kind", "wait_for"); put("seconds", seconds) })
                        put("target", JsonObject(emptyMap()))
                        put("optional", false)
                    })
                })
            })
        })
    }

    private fun sampleObservation(
        pkg: String,
        title: String,
        elements: List<AccessibilityElement>,
    ) = AccessibilityObservation(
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
                title = title,
                packageName = pkg,
                active = true,
                focused = true,
                bounds = TargetBounds(0, 0, 1080, 2400),
            ),
        ),
        elements = elements,
        truncated = false,
    )

    private fun sampleEditor(id: Int, pkg: String, focused: Boolean) = AccessibilityElement(
        id = id,
        role = "text_field",
        label = "Body",
        value = "old",
        hint = null,
        stateDescription = null,
        viewId = "$pkg:id/el_$id",
        packageName = pkg,
        className = "android.widget.EditText",
        bounds = TargetBounds(10, 10, 200, 100),
        actions = setOf("click", "fill"),
        enabled = true,
        visible = true,
        focused = focused,
        selected = false,
        checked = null,
        isProtected = false,
        controllerOwned = false,
        target = PhoneControlTargetIdentity(
            snapshotGeneration = 1L,
            displayId = 0,
            windowId = 1L,
            packageOrSurface = pkg,
            nodeOrDocumentIdentity = "1:$id",
            bounds = TargetBounds(10, 10, 200, 100),
            observationTimestampMs = 100L,
        ),
    )

    private val sampleTarget = AccessibilityTextTarget(
        id = 10,
        identity = PhoneControlTargetIdentity(
            snapshotGeneration = 1L,
            displayId = 0,
            windowId = 1L,
            packageOrSurface = "com.example.app",
            nodeOrDocumentIdentity = "1:10",
            bounds = TargetBounds(10, 10, 200, 100),
            observationTimestampMs = 100L,
        ),
        authority = AccessibilityTargetAuthority.ROUTINE,
    )
}
