package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.Base64
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidHostContractTest {

    @Test
    fun allToolsEmitCanonicalCoreAnswerSchemaForDoneProblemAndStopped() {
        val el = sampleElement(id = 1, role = "button", label = "Go", bounds = TargetBounds(10, 10, 110, 60))
        val obs = sampleObservation(listOf(el))
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs))
        val platform = FakeHandsPlatform(
            observation = obs,
            shellProvider = "shizuku_shell",
            shellResult = ShellCommandStatus(true, "ok", "ok", stdout = "ok\n", exitCode = 0, providerId = "shizuku_shell"),
        )
        val hands = AndroidHostHands(eyes, platform)

        val requests = listOf(
            "steps" to buildJsonObject {
                put("call", "c1"); put("tool", "act")
                put("work", buildJsonObject {
                    put("kind", "steps")
                    put("plan", buildJsonObject {
                        put("steps", buildJsonArray {
                            add(buildJsonObject {
                                put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                                put("target", buildJsonObject { put("id", 1); put("name", "Go") })
                                put("optional", false)
                            })
                        })
                    })
                })
            },
            "batch" to buildJsonObject {
                put("call", "c2"); put("tool", "batch")
                put("work", buildJsonObject {
                    put("kind", "batch")
                    put("batch", buildJsonObject {
                        put("passes", buildJsonObject {
                            put("kind", "rows")
                            put("passes", buildJsonArray {
                                add(buildJsonObject {
                                    put("label", "row1")
                                    put("steps", buildJsonArray {
                                        add(buildJsonObject {
                                            put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                                            put("target", buildJsonObject { put("id", 1); put("name", "Go") })
                                            put("optional", false)
                                        })
                                    })
                                })
                            })
                        })
                    })
                })
            },
            "look" to buildJsonObject {
                put("call", "c3"); put("tool", "look")
                put("work", buildJsonObject {
                    put("kind", "look")
                    put("request", buildJsonObject { put("screen", JsonNull); put("name", ""); put("area", JsonNull) })
                })
            },
            "read" to buildJsonObject {
                put("call", "c4"); put("tool", "read")
                put("work", buildJsonObject { put("kind", "read"); put("passage", buildJsonObject { put("from", 0) }) })
            },
            "program" to buildJsonObject {
                put("call", "c5"); put("tool", "run_program")
                put("work", buildJsonObject { put("kind", "program"); put("request", buildJsonObject { put("source", "echo hi") }) })
            },
            "open_url" to buildJsonObject {
                put("call", "c6"); put("tool", "open_url")
                put("work", buildJsonObject { put("kind", "open_url"); put("url", "https://example.test") })
            },
            "system" to buildJsonObject {
                put("call", "c7"); put("tool", "system")
                put("work", buildJsonObject { put("kind", "system"); put("request", buildJsonObject { put("action", "volume_get") }) })
            },
            "playback" to buildJsonObject {
                put("call", "c8"); put("tool", "playback")
                put("work", buildJsonObject { put("kind", "playback"); put("action", "pause") })
            },
            "native" to buildJsonObject {
                put("call", "c9"); put("tool", "native")
                put("work", buildJsonObject {
                    put("kind", "native")
                    put("calls", buildJsonArray {
                        add(buildJsonObject { put("name", "key"); put("args", buildJsonObject { put("keys", "enter") }) })
                    })
                })
            },
        )

        for ((label, req) in requests) {
            val report = hands.handleCall("hands.execute", req).jsonObject
            val answer = report["answer"]!!.jsonObject
            assertEquals("$label status", "done", answer["status"]!!.jsonPrimitive.content)
            assertTrue("$label finished_steps", answer["finished_steps"]!!.jsonPrimitive.int >= 1)
            assertTrue("$label of", answer["of"]!!.jsonPrimitive.int >= 1)
            assertNull("$label must not carry legacy ok", answer["ok"])
            if (answer.containsKey("notes")) {
                assertTrue("$label notes must be non-empty", answer["notes"]!!.jsonArray.isNotEmpty())
            }
        }

        // Problem case schema.
        val errReport = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "c-err"); put("tool", "open_url")
                put("work", buildJsonObject { put("kind", "open_url"); put("url", "file:///etc/passwd") })
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("problem", errReport["status"]!!.jsonPrimitive.content)
        assertEquals(0, errReport["finished_steps"]!!.jsonPrimitive.int)
        assertEquals(1, errReport["of"]!!.jsonPrimitive.int)
        assertFalse(errReport["problem"]!!.jsonPrimitive.content.isBlank())
    }

    @Test
    fun lookHandlesNullAreaAsFullScreenAndBoxNormAsZoomedView() {
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = sampleObservation(emptyList())))
        val hands = AndroidHostHands(eyes, FakeHandsPlatform())

        val fullReport = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "look-full"); put("tool", "look")
                put("work", buildJsonObject {
                    put("kind", "look")
                    put("request", buildJsonObject { put("screen", 1); put("name", ""); put("area", JsonNull) })
                })
            },
        ).jsonObject
        val fullAnswer = fullReport["answer"]!!.jsonObject
        assertEquals("done", fullAnswer["status"]!!.jsonPrimitive.content)
        assertNull(fullAnswer["zoomed"])
        assertNull(fullAnswer["image"])
        assertEquals(Base64.getEncoder().encodeToString(byteArrayOf(1, 2, 3)), fullReport["view"]!!.jsonObject["jpeg_b64"]!!.jsonPrimitive.content)

        val zoomReport = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "look-zoom"); put("tool", "look")
                put("work", buildJsonObject {
                    put("kind", "look")
                    put("request", buildJsonObject {
                        put("screen", 1); put("name", "header")
                        put("area", buildJsonArray { add(100); add(50); add(500); add(300) })
                    })
                })
            },
        ).jsonObject
        val zoomAnswer = zoomReport["answer"]!!.jsonObject
        assertEquals("done", zoomAnswer["status"]!!.jsonPrimitive.content)
        assertTrue(zoomAnswer["zoomed"]!!.jsonPrimitive.boolean)
        assertEquals(Base64.getEncoder().encodeToString(byteArrayOf(4, 5)), zoomReport["view"]!!.jsonObject["jpeg_b64"]!!.jsonPrimitive.content)
    }

    @Test
    fun partialWindowCaptureUsesCropBoundsAsScreenArea() {
        val display = CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1)
        val cropped = resolveCapturedScreen(display, TargetBounds(100, 200, 900, 1400))
        assertEquals(CoreArea(100, 200, 800, 1200), cropped.area)
        assertEquals(display, resolveCapturedScreen(display, null))
        assertEquals(display, resolveCapturedScreen(display, TargetBounds(100, 100, 100, 200)))

        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = sampleObservation(emptyList()), capturedScreen = cropped))
        val hands = AndroidHostHands(eyes, FakeHandsPlatform())
        val lookReport = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "c-crop"); put("tool", "look")
                put("work", buildJsonObject { put("kind", "look"); put("request", buildJsonObject { put("area", JsonNull) }) })
            },
        ).jsonObject
        val screenArea = lookReport["view"]!!.jsonObject["screen"]!!.jsonObject["area"]!!.jsonObject
        assertEquals(100, screenArea["left"]!!.jsonPrimitive.int)
        assertEquals(200, screenArea["top"]!!.jsonPrimitive.int)
        assertEquals(800, screenArea["width"]!!.jsonPrimitive.int)
        assertEquals(1200, screenArea["height"]!!.jsonPrimitive.int)
        // Model coordinate (500, 500) must map to center of cropBounds (500, 800), not full display (540, 1200).
        assertEquals(500 to 800, cropped.toPixels(500.0, 500.0))
    }

    @Test
    fun turnOnAndTurnOffCheckStateAndVerifyPostcondition() {
        val onEl = sampleElement(id = 5, role = "switch", label = "Wi-Fi", checked = true, bounds = TargetBounds(0, 0, 100, 50))
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = sampleObservation(listOf(onEl))))
        val platform = FakeHandsPlatform(observation = sampleObservation(listOf(onEl)))
        val hands = AndroidHostHands(eyes, platform)

        // Already on -> no-op, zero clicks.
        val noop = executeSwitch(hands, id = 5, name = "Wi-Fi", on = true)
        assertEquals("done", noop["status"]!!.jsonPrimitive.content)
        assertTrue(noop["notes"]!!.jsonArray[0].jsonPrimitive.content.contains("already on"))
        assertTrue(platform.clickedNodes.isEmpty())

        // Off -> on verified.
        val offEl = sampleElement(id = 5, role = "switch", label = "Wi-Fi", checked = false, bounds = TargetBounds(0, 0, 100, 50))
        platform.observation = sampleObservation(listOf(offEl))
        platform.setActNodeHandler { _, _ ->
            platform.observation = sampleObservation(listOf(onEl))
            ActionOutcome(true, "ok", verified = true)
        }
        val turnedOn = executeSwitch(hands, id = 5, name = "Wi-Fi", on = true)
        assertEquals("done", turnedOn["status"]!!.jsonPrimitive.content)
        assertEquals(1, platform.clickedNodes.size)

        // Off -> stays off -> problem!
        platform.clickedNodes.clear()
        platform.observation = sampleObservation(listOf(offEl))
        platform.setActNodeHandler { _, _ -> ActionOutcome(true, "ok", verified = false) }
        val stuck = executeSwitch(hands, id = 5, name = "Wi-Fi", on = true)
        assertEquals("problem", stuck["status"]!!.jsonPrimitive.content)
        assertEquals("postcondition_not_verified", stuck["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
    }

    @Test
    fun targetSafetyChecksIdAgreementNearestMatchStalenessVetBlockAndVisualRevision() {
        val far = sampleElement(id = 1, role = "button", label = "Save Item", bounds = TargetBounds(0, 100, 100, 150))
        val near = sampleElement(id = 2, role = "button", label = "Save Item", bounds = TargetBounds(0, 1800, 100, 1850))
        val obs = sampleObservation(listOf(far, near))
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = obs, capturedRevision = 77L))
        val platform = FakeHandsPlatform(observation = obs)
        var vetCalled = 0
        val vetDecision = AtomicReference<ResolvedTargetVetOutcome>(ResolvedTargetVetOutcome.Allowed)
        val hands = AndroidHostHands(
            eyes = eyes,
            platform = platform,
            vetResolvedTarget = {
                vetCalled += 1
                vetDecision.get()
            },
        )

        // Mismatched #id (id=1 says "Save Item", asked name="Delete") must NOT click #1!
        val badId = hands.handleCall(
            "hands.execute",
            clickRequest(target = buildJsonObject { put("id", 1); put("name", "Delete") }),
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("problem", badId["status"]!!.jsonPrimitive.content)
        assertTrue(platform.clickedNodes.isEmpty())

        // Name + point picks nearest matching control (#2), not first (#1).
        val nearest = hands.handleCall(
            "hands.execute",
            clickRequest(target = buildJsonObject {
                put("name", "Save Item")
                put("point", buildJsonArray { add(50); add(760) })
            }),
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("done", nearest["status"]!!.jsonPrimitive.content)
        assertEquals(listOf(2), platform.clickedNodes)

        // Stale view (front_id changed since note_shown) rejects cached #id click.
        val staleView = CoreView(
            screen = CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1),
            frontId = 99L,
            frontTitle = "Old Screen",
            glanceB64 = Base64.getEncoder().encodeToString(ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT)),
            snapshot = CoreSnapshot(controls = listOf(CoreControlSummary(id = 1, kind = "button", name = "Save Item", x = 50, y = 50))),
        )
        hands.handleEvent(
            "hands.note_shown",
            buildJsonObject {
                put("view", controlCoreJson.encodeToJsonElement(CoreView.serializer(), staleView))
            }.toString().toByteArray(Charsets.UTF_8),
        )
        platform.clickedNodes.clear()
        val staleRes = hands.handleCall(
            "hands.execute",
            clickRequest(target = buildJsonObject { put("id", 1); put("name", "Save Item") }),
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("stale_target", staleRes["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.clickedNodes.isEmpty())

        // Clear stale note_shown, then test vetResolvedTarget blocking point tap before gesture fires AND visual revision passing.
        hands.handleEvent("hands.note_shown", """{"view":null}""".toByteArray(Charsets.UTF_8))
        vetDecision.set(ResolvedTargetVetOutcome.Denied(reason = "wrong control"))
        val blocked = hands.handleCall(
            "hands.execute",
            clickRequest(target = buildJsonObject { put("point", buildJsonArray { add(500); add(500) }) }),
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("wrong_target", blocked["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(vetCalled >= 1)
        assertTrue(platform.tapVisualRevisions.isEmpty())

        vetDecision.set(ResolvedTargetVetOutcome.Allowed)
        val tapped = hands.handleCall(
            "hands.execute",
            clickRequest(target = buildJsonObject { put("point", buildJsonArray { add(500); add(500) }) }),
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("done", tapped["status"]!!.jsonPrimitive.content)
        assertEquals(listOf(77L), platform.tapVisualRevisions)
    }

    @Test
    fun waitForAndInputHeldStopImmediatelyOnRetire() {
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = sampleObservation(emptyList())))
        val platform = FakeHandsPlatform(observation = sampleObservation(emptyList()))
        val hands = AndroidHostHands(eyes, platform)

        // 1. wait_for(30s) stops immediately when retired.
        val waitResult = AtomicReference<JsonObject?>(null)
        val waitDone = CountDownLatch(1)
        val waitThread = thread {
            waitResult.set(
                hands.handleCall(
                    "hands.execute",
                    buildJsonObject {
                        put("call", "wait-1"); put("tool", "act")
                        put("work", buildJsonObject {
                            put("kind", "steps")
                            put("plan", buildJsonObject {
                                put("steps", buildJsonArray {
                                    add(buildJsonObject {
                                        put("action", buildJsonObject { put("kind", "wait_for"); put("seconds", 30) })
                                        put("target", JsonObject(emptyMap()))
                                        put("optional", false)
                                    })
                                })
                            })
                        })
                    },
                ).jsonObject,
            )
            waitDone.countDown()
        }
        val waitStart = System.currentTimeMillis()
        while (hands.activeJobCount() == 0 && System.currentTimeMillis() - waitStart < 1_000L) {
            Thread.sleep(5)
        }
        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke") })
        assertTrue("wait_for must abort quickly on retire", waitDone.await(2, TimeUnit.SECONDS))
        waitThread.join(1_000)
        val waitAnswer = waitResult.get()!!["answer"]!!.jsonObject
        assertEquals("stopped", waitAnswer["status"]!!.jsonPrimitive.content)
        assertEquals("the user started speaking", waitAnswer["because"]!!.jsonPrimitive.content)
        assertNotNull(waitAnswer["next"])

        // 2. inputHeld pauses pointer tap until released.
        hands.handleCall("hands.begin_task", JsonObject(emptyMap()))
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", true) })
        val heldDone = CountDownLatch(1)
        val heldResult = AtomicReference<JsonObject?>(null)
        val heldThread = thread {
            heldResult.set(
                hands.handleCall(
                    "hands.execute",
                    clickRequest(target = buildJsonObject { put("point", buildJsonArray { add(500); add(500) }) }),
                ).jsonObject,
            )
            heldDone.countDown()
        }
        Thread.sleep(100)
        assertTrue("inputHeld must pause tap before firing", platform.tapVisualRevisions.isEmpty())
        hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
        assertTrue(heldDone.await(2, TimeUnit.SECONDS))
        heldThread.join(1_000)
        assertEquals("done", heldResult.get()!!["answer"]!!.jsonObject["status"]!!.jsonPrimitive.content)
        assertEquals(1, platform.tapVisualRevisions.size)
    }

    private fun executeSwitch(hands: AndroidHostHands, id: Int, name: String, on: Boolean): JsonObject =
        hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "sw-1"); put("tool", "act")
                put("work", buildJsonObject {
                    put("kind", "steps")
                    put("plan", buildJsonObject {
                        put("steps", buildJsonArray {
                            add(buildJsonObject {
                                put("action", buildJsonObject { put("kind", "switch"); put("on", on) })
                                put("target", buildJsonObject { put("id", id); put("name", name) })
                                put("optional", false)
                            })
                        })
                    })
                })
            },
        ).jsonObject["answer"]!!.jsonObject

    private fun clickRequest(target: JsonObject): JsonObject = buildJsonObject {
        put("call", "clk-1"); put("tool", "act"); put("goal", "Save the item")
        put("work", buildJsonObject {
            put("kind", "steps")
            put("plan", buildJsonObject {
                put("steps", buildJsonArray {
                    add(buildJsonObject {
                        put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                        put("target", target)
                        put("optional", false)
                    })
                })
            })
        })
    }

    private fun sampleObservation(elements: List<AccessibilityElement>): AccessibilityObservation =
        AccessibilityObservation(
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
                    title = "Test App",
                    packageName = "com.example",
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
        checked: Boolean? = null,
        bounds: TargetBounds,
    ): AccessibilityElement = AccessibilityElement(
        id = id,
        role = role,
        label = label,
        value = null,
        hint = null,
        stateDescription = null,
        viewId = "com.example:id/el_$id",
        packageName = "com.example",
        className = "android.widget.View",
        bounds = bounds,
        actions = if (checked != null) setOf("click", "toggle") else setOf("click"),
        enabled = true,
        visible = true,
        focused = false,
        selected = false,
        checked = checked,
        isProtected = false,
        controllerOwned = false,
        target = PhoneControlTargetIdentity(
            snapshotGeneration = 1L,
            displayId = 0,
            windowId = 1L,
            packageOrSurface = "com.example",
            nodeOrDocumentIdentity = "1:$id",
            bounds = bounds,
            observationTimestampMs = 100L,
        ),
    )
}
