package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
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
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidHostSafetyRegressionTest {

    @Test
    fun retiredGenerationBlocksLateExecuteAndAllowsFreshGeneration() {
        val el = sampleElement(id = 1, role = "button", label = "Save", pkg = "com.example.app")
        val obs = sampleObservation("com.example.app", "Editor", listOf(el))
        val platform = FakeHandsPlatform(observation = obs)
        val hands = AndroidHostHands(AndroidHostEyes(FakeEyesPlatform(observation = obs)), platform)

        val retireResp = hands.handleCall(
            "hands.retire",
            buildJsonObject {
                put("reason", "user_spoke")
                put("generation", 1)
            },
        ).jsonObject
        assertEquals(1, retireResp["generation"]!!.jsonPrimitive.content.toInt())

        val staleReport = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("generation", 1)
                put("call", "c-old")
                put("tool", "act")
                put("work", clickWork(id = 1, name = "Save"))
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("stopped", staleReport["status"]!!.jsonPrimitive.content)
        assertTrue(platform.clickedNodes.isEmpty())
        assertTrue(platform.tapVisualRevisions.isEmpty())

        val freshReport = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("generation", 2)
                put("call", "c-new")
                put("tool", "act")
                put("work", clickWork(id = 1, name = "Save"))
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("done", freshReport["status"]!!.jsonPrimitive.content)
        assertEquals(listOf(1), platform.clickedNodes)
    }

    @Test
    fun staleRetireDoesNotCancelNewerRunningGeneration() {
        val obs = sampleObservation("com.example.app", "Editor", emptyList())
        val platform = FakeHandsPlatform(observation = obs)
        var frameCalls = 0
        val eyesPlatform = FakeEyesPlatform(
            observation = obs,
            onCapture = {
                val rev = if (++frameCalls >= 3) 2L else 1L
                val fill = if (rev == 2L) 120.toByte() else 0.toByte()
                EyesCapturedFrame(CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1), byteArrayOf(1, 2, rev.toByte()), ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { fill }, visualRevision = rev)
            },
        )
        val hands = AndroidHostHands(AndroidHostEyes(eyesPlatform), platform)

        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke"); put("generation", 1) })
        hands.handleCall("hands.begin_task", JsonObject(emptyMap()))
        val started = CountDownLatch(1); val finished = CountDownLatch(1); val result = AtomicReference<JsonObject?>(null)
        val execReq = buildJsonObject {
            put("generation", 2); put("call", "c-gen2"); put("tool", "act")
            put("work", buildJsonObject {
                put("kind", "steps")
                put("plan", buildJsonObject {
                    put("steps", buildJsonArray {
                        add(buildJsonObject { put("action", buildJsonObject { put("kind", "wait_for"); put("seconds", 1) }); put("target", JsonObject(emptyMap())); put("optional", false) })
                    })
                })
            })
        }
        val worker = thread { started.countDown(); result.set(hands.handleCall("hands.execute", execReq).jsonObject); finished.countDown() }
        assertTrue(started.await(1, TimeUnit.SECONDS))
        Thread.sleep(60)
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "old_reason"); put("generation", 1) })
        assertTrue(finished.await(3, TimeUnit.SECONDS))
        worker.join(1_000)
        assertEquals("done", result.get()!!["answer"]!!.jsonObject["status"]!!.jsonPrimitive.content)
        val reason = { hands.handleCall("hands.taken_over", JsonObject(emptyMap())).jsonObject["reason"]?.jsonPrimitive?.contentOrNull }
        assertNull(reason())
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke"); put("generation", 1) }); assertNull(reason())
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke"); put("generation", 0) }); assertNull(reason())
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke"); put("generation", 2) }); assertEquals("user_spoke", reason())
        hands.handleCall("hands.begin_task", JsonObject(emptyMap()))
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "pressed_stop") }); assertEquals("pressed_stop", reason())
    }

    @Test
    fun appConstraintProtectsPlansAndBatchesIncludingFocusChangesAndInputHold() {
        val editorField = sampleElement(
            id = 10, role = "text_field", label = "Body", pkg = "com.example.editor", focused = true,
            actions = setOf("click", "fill"),
        )
        val otherField = sampleElement(
            id = 20, role = "text_field", label = "Other", pkg = "com.other.app", focused = true,
            actions = setOf("click", "fill"),
        )
        val editorObs = sampleObservation("com.example.editor", "Document", listOf(editorField), generation = 1L)
        val otherObs = sampleObservation("com.other.app", "Other Window", listOf(otherField), generation = 2L)
        val platform = FakeHandsPlatform(observation = editorObs)
        val hands = AndroidHostHands(AndroidHostEyes(FakeEyesPlatform(observation = editorObs)), platform)

        // Matching plan succeeds and pins expectedSurface.
        val okPlan = hands.handleCall("hands.execute", typePlanReq("com.example.editor", "alpha", replace = true))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("done", okPlan["status"]!!.jsonPrimitive.content)
        assertEquals(1, platform.typedCalls.size)
        assertEquals("com.example.editor", platform.typedCalls.single().third?.packageName)

        // Mismatched foreground app blocks type, replace, and press with zero input.
        platform.typedCalls.clear()
        platform.sentKeys.clear()
        platform.observation = otherObs
        val badPlan = hands.handleCall("hands.execute", typePlanReq("com.example.editor", "secret", replace = true))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", badPlan["status"]!!.jsonPrimitive.content)
        assertEquals("wrong_foreground_app", badPlan["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())

        val badKey = hands.handleCall("hands.execute", pressPlanReq("com.example.editor", "enter"))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", badKey["status"]!!.jsonPrimitive.content)
        assertEquals("wrong_foreground_app", badKey["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.sentKeys.isEmpty())

        // Unknown foreground identity blocks input.
        platform.observation = null
        val unknownApp = hands.handleCall("hands.execute", typePlanReq("com.example.editor", "secret", replace = false))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", unknownApp["status"]!!.jsonPrimitive.content)
        assertEquals("wrong_foreground_app", unknownApp["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())

        // Mismatched focused field inside matching foreground window blocks input.
        platform.observation = sampleObservation("com.example.editor", "Document", listOf(otherField), generation = 3L)
        val wrongField = hands.handleCall("hands.execute", typePlanReq("com.example.editor", "secret", replace = true))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", wrongField["status"]!!.jsonPrimitive.content)
        assertEquals("wrong_foreground_app", wrongField["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())

        // Mid-plan focus change after inputHeld pause blocks typing.
        platform.observation = editorObs
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
        val heldDone = CountDownLatch(1)
        val heldAnswer = AtomicReference<JsonObject?>(null)
        val heldThread = thread {
            heldAnswer.set(
                hands.handleCall("hands.execute", typePlanReq("com.example.editor", "held", replace = true))
                    .jsonObject["answer"]!!.jsonObject,
            )
            heldDone.countDown()
        }
        Thread.sleep(80)
        platform.observation = otherObs
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(heldDone.await(2, TimeUnit.SECONDS))
        heldThread.join(1_000)
        assertEquals("problem", heldAnswer.get()!!["status"]!!.jsonPrimitive.content)
        assertEquals("wrong_foreground_app", heldAnswer.get()!!["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())

        // Mid-batch focus change stops after pass 1 and never types into the wrong app.
        platform.typedCalls.clear()
        platform.observation = editorObs
        platform.onTypeText = { _, _, _ ->
            platform.observation = otherObs
            ActionOutcome(true, "ok")
        }
        val batchRes = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "b-1"); put("tool", "batch")
                put("work", buildJsonObject {
                    put("kind", "batch")
                    put("batch", buildJsonObject {
                        put("app", "com.example.editor")
                        put("after_each", "text entered")
                        put("passes", buildJsonObject {
                            put("kind", "rows")
                            put("passes", buildJsonArray {
                                add(rowPass("r1", "first"))
                                add(rowPass("r2", "second"))
                            })
                        })
                    })
                })
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("problem", batchRes["status"]!!.jsonPrimitive.content)
        assertEquals(1, platform.typedCalls.size)
        assertEquals("first", platform.typedCalls.single().first)

        // Mid-plan focus change: step 1 shifts focus, step 2 refuses to type into the wrong app.
        platform.typedCalls.clear()
        platform.onTypeText = null
        val triggerBtn = sampleElement(id = 11, role = "button", label = "Switch", pkg = "com.example.editor")
        platform.observation = sampleObservation("com.example.editor", "Document", listOf(triggerBtn, editorField), generation = 4L)
        platform.setActNodeHandler { _, _ ->
            platform.observation = otherObs
            ActionOutcome(true, "ok", verified = true)
        }
        val midPlan = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "mp-1"); put("tool", "act")
                put("work", buildJsonObject {
                    put("kind", "steps")
                    put("plan", buildJsonObject {
                        put("app", "com.example.editor")
                        put("steps", buildJsonArray {
                            add(buildJsonObject {
                                put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                                put("target", buildJsonObject { put("id", 11); put("name", "Switch") })
                                put("optional", false)
                            })
                            add(buildJsonObject {
                                put("action", buildJsonObject { put("kind", "type"); put("text", "late"); put("replace", false) })
                                put("target", JsonObject(emptyMap()))
                                put("optional", false)
                            })
                        })
                    })
                })
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("problem", midPlan["status"]!!.jsonPrimitive.content)
        assertEquals("wrong_foreground_app", midPlan["steps"]!!.jsonArray[1].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())

        // Batch `every` rejects keyboard input when app does not match foreground window.
        platform.typedCalls.clear()
        platform.observation = otherObs
        val everyBatch = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "be-1"); put("tool", "batch")
                put("work", buildJsonObject {
                    put("kind", "batch")
                    put("batch", buildJsonObject {
                        put("app", "com.example.editor")
                        put("after_each", "text entered")
                        put("passes", buildJsonObject {
                            put("kind", "every")
                            put("name", "Other")
                            put("steps", buildJsonArray {
                                add(buildJsonObject {
                                    put("action", buildJsonObject { put("kind", "type"); put("text", "nope"); put("replace", false) })
                                    put("target", JsonObject(emptyMap()))
                                    put("optional", false)
                                })
                            })
                        })
                    })
                })
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("problem", everyBatch["status"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())

        // Guard check inside AndroidHostHandsSystem prevents side effects when retired.
        val system = AndroidHostHandsSystem(AndroidHostEyes(FakeEyesPlatform(observation = editorObs)), platform)
        val stoppedClip = kotlinx.coroutines.runBlocking {
            system.executeSystem(
                "clipboard_set",
                buildJsonObject { put("text", "blocked") },
                dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner(
                    dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlOperationId(99L, 1L, "retired"),
                ),
                guardCheck = { false },
            )
        }
        assertEquals("stopped", stoppedClip["status"]!!.jsonPrimitive.content)
        assertTrue(platform.clipboardWrites.isEmpty())
    }

    @Test
    fun systemValidationRejectsMissingArgumentsAndDistinguishesExplicitEmptyClipboardText() {
        val obs = sampleObservation("com.example.app", "App", emptyList())
        val platform = FakeHandsPlatform(observation = obs)
        val hands = AndroidHostHands(AndroidHostEyes(FakeEyesPlatform(observation = obs)), platform)

        fun execSystem(req: JsonObject): JsonObject = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "sys"); put("tool", "system")
                put("work", buildJsonObject {
                    put("kind", "system")
                    put("request", req)
                })
            },
        ).jsonObject["answer"]!!.jsonObject

        val invalidRequests = listOf(
            buildJsonObject { put("action", "clipboard_set") },
            buildJsonObject { put("action", "clipboard_set"); put("text", JsonNull) },
            buildJsonObject { put("action", "clipboard_set"); put("text", 42) },
            buildJsonObject { put("action", "volume_set") },
            buildJsonObject { put("action", "volume_set"); put("value", "50") },
            buildJsonObject { put("action", "list_files") },
            buildJsonObject { put("action", "exact_edit"); put("path", "/tmp/a"); put("expected_sha256", "abc"); put("replacements", buildJsonArray {}) },
            buildJsonObject {
                put("action", "exact_edit"); put("path", "/tmp/a"); put("expected_sha256", "abc")
                put("replacements", buildJsonArray { add(buildJsonObject { put("old_text", "x") }) })
            },
            buildJsonObject { put("action", "save_artifact"); put("artifact_id", "a1") },
            buildJsonObject { put("action", "read_artifact") },
            buildJsonObject { put("action", "browser_history") },
            buildJsonObject { put("action", "browser_history"); put("direction", "sideways") },
            buildJsonObject { put("action", "browser_eval"); put("code", "  ") },
            buildJsonObject { put("action", "browser_dialog") },
            buildJsonObject { put("action", "browser_dialog"); put("accept", "true") },
            buildJsonObject { put("action", "browser_upload"); put("selector", "#f") },
            buildJsonObject { put("action", "browser_wait_for") },
            buildJsonObject { put("action", "launch_app") },
            buildJsonObject { put("action", "settings") },
        )
        for (req in invalidRequests) {
            val answer = execSystem(req)
            assertEquals("invalid_arguments expected for $req", "problem", answer["status"]!!.jsonPrimitive.content)
            assertEquals("invalid_arguments", answer["code"]!!.jsonPrimitive.content)
        }
        assertTrue(platform.clipboardWrites.isEmpty())
        assertTrue(platform.systemSideEffects.isEmpty())
        assertTrue(platform.launchedApps.isEmpty())

        // Explicit empty string is accepted and clears the clipboard cleanly.
        val emptyClip = execSystem(buildJsonObject { put("action", "clipboard_set"); put("text", "") })
        assertEquals("done", emptyClip["status"]!!.jsonPrimitive.content)
        assertEquals(listOf(""), platform.clipboardWrites)

        val nonEmptyClip = execSystem(buildJsonObject { put("action", "clipboard_set"); put("text", "sample") })
        assertEquals("done", nonEmptyClip["status"]!!.jsonPrimitive.content)
        assertEquals(listOf("", "sample"), platform.clipboardWrites)
    }

    @Test
    fun failedVetEnvelopesBlockStateChangingTapsAndApplySharedFallbackPolicy() {
        val obs = sampleObservation("com.example.app", "App", emptyList())
        val platform = FakeHandsPlatform(observation = obs)
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs))

        assertTrue(decodeVetResolvedTargetEnvelope(null) is ResolvedTargetVetOutcome.Unavailable)
        assertTrue(decodeVetResolvedTargetEnvelope(ByteArray(0)) is ResolvedTargetVetOutcome.Unavailable)
        assertTrue(decodeVetResolvedTargetEnvelope("not-json".toByteArray()) is ResolvedTargetVetOutcome.Unavailable)
        assertTrue(
            decodeVetResolvedTargetEnvelope(
                JniControlCoreBridge().vetResolvedTarget(0L, "{}".toByteArray()),
            ) is ResolvedTargetVetOutcome.Unavailable,
        )
        assertEquals(
            ResolvedTargetVetOutcome.Allowed,
            decodeVetResolvedTargetEnvelope("""{"ok":true,"result":{"kind":"allowed"}}""".toByteArray()),
        )
        assertEquals(
            ResolvedTargetVetOutcome.Denied("nope", doubted = true),
            decodeVetResolvedTargetEnvelope(
                """{"ok":true,"result":{"kind":"denied","reason":"nope","doubted":true}}""".toByteArray(),
            ),
        )
        assertEquals(
            ResolvedTargetVetOutcome.Stopped("withdrawn"),
            decodeVetResolvedTargetEnvelope(
                """{"ok":true,"result":{"kind":"stopped","reason":"withdrawn"}}""".toByteArray(),
            ),
        )

        val blockingCases = listOf(
            "malformed" to { _: ByteArray -> decodeVetResolvedTargetEnvelope("{bad".toByteArray()) },
            "missing_session" to { _: ByteArray ->
                decodeVetResolvedTargetEnvelope(JniControlCoreBridge().vetResolvedTarget(0L, "{}".toByteArray()))
            },
            "bridge_throw" to { _: ByteArray -> throw IllegalStateException("bridge down") },
        )
        for ((label, vetFn) in blockingCases) {
            platform.tapVisualRevisions.clear()
            val hands = AndroidHostHands(eyes, platform, vetResolvedTarget = vetFn)
            val ans = hands.handleCall("hands.execute", pointTapReq(changesState = true, preVetAnswered = false))
                .jsonObject["answer"]!!.jsonObject
            assertEquals("$label status", "problem", ans["status"]!!.jsonPrimitive.content)
            assertEquals("$label code", "vet_unavailable", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
            assertTrue("$label must perform 0 taps", platform.tapVisualRevisions.isEmpty())
        }

        // Explicit Stopped -> stopped, 0 taps.
        platform.tapVisualRevisions.clear()
        val stoppedHands = AndroidHostHands(
            eyes = eyes,
            platform = platform,
            vetResolvedTarget = { ResolvedTargetVetOutcome.Stopped("user_spoke") },
        )
        val stoppedAns = stoppedHands.handleCall("hands.execute", pointTapReq(changesState = true, preVetAnswered = true))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("stopped", stoppedAns["status"]!!.jsonPrimitive.content)
        assertTrue(platform.tapVisualRevisions.isEmpty())

        // Explicit Denied -> wrong_target, 0 taps.
        val deniedHands = AndroidHostHands(
            eyes = eyes,
            platform = platform,
            vetResolvedTarget = { ResolvedTargetVetOutcome.Denied("mismatch", true) },
        )
        val deniedAns = deniedHands.handleCall("hands.execute", pointTapReq(changesState = true, preVetAnswered = true))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("wrong_target", deniedAns["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.tapVisualRevisions.isEmpty())

        // Unavailable with preVetAnswered=true -> allowed, 1 tap.
        val unavailableHands = AndroidHostHands(
            eyes = eyes,
            platform = platform,
            vetResolvedTarget = { ResolvedTargetVetOutcome.Unavailable("timeout") },
        )
        val preVetOk = unavailableHands.handleCall("hands.execute", pointTapReq(changesState = true, preVetAnswered = true))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("done", preVetOk["status"]!!.jsonPrimitive.content)
        assertEquals(1, platform.tapVisualRevisions.size)

        // Unavailable with changesState=false -> allowed, 1 tap.
        platform.tapVisualRevisions.clear()
        val harmlessOk = unavailableHands.handleCall("hands.execute", pointTapReq(changesState = false, preVetAnswered = false))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("done", harmlessOk["status"]!!.jsonPrimitive.content)
        assertEquals(1, platform.tapVisualRevisions.size)
    }

    private fun clickWork(id: Int, name: String) = buildJsonObject {
        put("kind", "steps")
        put("plan", buildJsonObject {
            put("steps", buildJsonArray {
                add(buildJsonObject {
                    put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                    put("target", buildJsonObject { put("id", id); put("name", name) })
                    put("optional", false)
                })
            })
        })
    }

    private fun typePlanReq(app: String, text: String, replace: Boolean) = buildJsonObject {
        put("call", "t-1"); put("tool", "act")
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

    private fun pressPlanReq(app: String, keys: String) = buildJsonObject {
        put("call", "k-1"); put("tool", "act")
        put("work", buildJsonObject {
            put("kind", "steps")
            put("plan", buildJsonObject {
                put("app", app)
                put("steps", buildJsonArray {
                    add(buildJsonObject {
                        put("action", buildJsonObject { put("kind", "press"); put("keys", keys) })
                        put("target", JsonObject(emptyMap()))
                        put("optional", false)
                    })
                })
            })
        })
    }

    private fun rowPass(label: String, text: String) = buildJsonObject {
        put("label", label)
        put("steps", buildJsonArray {
            add(buildJsonObject {
                put("action", buildJsonObject { put("kind", "type"); put("text", text); put("replace", false) })
                put("target", JsonObject(emptyMap()))
                put("optional", false)
            })
        })
    }

    private fun pointTapReq(changesState: Boolean, preVetAnswered: Boolean) = buildJsonObject {
        put("call", "p-1"); put("tool", "act"); put("goal", "Tap control")
        put("changes_state", changesState)
        put("pre_vet_answered", preVetAnswered)
        put("work", buildJsonObject {
            put("kind", "steps")
            put("plan", buildJsonObject {
                put("steps", buildJsonArray {
                    add(buildJsonObject {
                        put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                        put("target", buildJsonObject { put("point", buildJsonArray { add(500); add(500) }) })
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
        generation: Long = 1L,
    ) = AccessibilityObservation(
        generation = generation,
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

    private fun sampleElement(
        id: Int,
        role: String,
        label: String,
        pkg: String,
        focused: Boolean = false,
        actions: Set<String> = setOf("click"),
    ) = AccessibilityElement(
        id = id,
        role = role,
        label = label,
        value = null,
        hint = null,
        stateDescription = null,
        viewId = "$pkg:id/el_$id",
        packageName = pkg,
        className = "android.widget.View",
        bounds = TargetBounds(10, 10, 200, 100),
        actions = actions,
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
}
