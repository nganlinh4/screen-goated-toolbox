package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.Base64
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.OkHttpClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidHostAdaptersTest {

    @Test
    fun eyesPageTextSeparatesVisibleViewportFromOffscreenCdpAndRedactsPasswords() {
        val eyesPlatform = FakeEyesPlatform(
            observation = sampleObservation(
                elements = listOf(
                    element(id = 1, label = "Header visible", bounds = TargetBounds(0, 100, 1080, 200)),
                    element(
                        id = 2,
                        role = "text_field",
                        label = "super-secret-password",
                        value = "hunter2",
                        hint = "Password hint",
                        state = "weak",
                        isProtected = true,
                        bounds = TargetBounds(0, 250, 1080, 350),
                    ),
                ),
            ),
            cdpPage = CdpPageSnapshot(
                fullText = "Above fold\nHeader visible\nFar below footer",
                url = "https://example.com/article",
                truncated = false,
            ),
        )
        val eyes = AndroidHostEyes(eyesPlatform)

        val pageJson = eyes.handleCall("eyes.page_text", JsonObject(emptyMap())).jsonObject
        val visible = pageJson["visible"]!!.jsonPrimitive.content
        val full = pageJson["full"]!!.jsonPrimitive.content
        assertEquals("Header visible", visible)
        assertFalse(visible.contains("Above fold"))
        assertFalse(visible.contains("Far below footer"))
        assertFalse(visible.contains("super-secret-password"))
        assertFalse(visible.contains("hunter2"))
        assertEquals("Above fold\nHeader visible\nFar below footer", full)
        assertEquals("Above fold\n".length, pageJson["visible_offset"]!!.jsonPrimitive.int)

        val view = eyes.handleCall("eyes.look", JsonObject(emptyMap())).jsonObject
        val notes = view["notes"]!!.jsonPrimitive.content
        assertFalse(notes.contains("super-secret-password"))
        assertFalse(notes.contains("hunter2"))
        assertFalse(notes.contains("Password hint"))
        val controls = view["snapshot"]!!.jsonObject["controls"]!!.jsonArray
        val pw = controls[1].jsonObject
        assertEquals("", pw["name"]!!.jsonPrimitive.content)
        assertEquals("protected", pw["state"]!!.jsonPrimitive.content)
    }

    @Test
    fun eyesFindTargetsHonorsRejectedTargetsAndFallsBackToGrounder() {
        val eyesPlatform = FakeEyesPlatform(
            observation = sampleObservation(
                elements = listOf(
                    element(
                        id = 1,
                        role = "button",
                        label = "Continue",
                        viewId = "com.example:id/bad_continue",
                        bounds = TargetBounds(10, 10, 200, 80),
                    ),
                ),
            ),
            cdpPage = CdpPageSnapshot("Continue", "https://example.com/step1", false),
            groundedHit = GroundedHit(
                name = "Continue icon",
                area = CoreArea(300, 500, 100, 100),
                modelPoint = 324f to 229f,
            ),
        )
        val eyes = AndroidHostEyes(eyesPlatform)
        val request = buildJsonObject {
            put("query", "Continue")
            put(
                "rejected_targets",
                buildJsonArray {
                    add(
                        controlCoreJson.encodeToJsonElement(
                            CoreRejectedTarget.serializer(),
                            CoreRejectedTarget(
                                fromUrl = "https://example.com/step1",
                                resolvedName = "Continue",
                                resolvedKind = "button",
                                mark = "com.example:id/bad_continue",
                                area = CoreArea(10, 10, 190, 70),
                                reason = "wrong button",
                            ),
                        ),
                    )
                },
            )
        }
        val result = eyes.handleCall("eyes.find_targets", request).jsonObject
        assertEquals(0, result["matches"]!!.jsonArray.size)
        val topArea = result["area"]!!.jsonObject
        assertEquals(300, topArea["left"]!!.jsonPrimitive.int)
        val grounded = result["grounded"]!!.jsonObject
        assertEquals("Continue icon", grounded["name"]!!.jsonPrimitive.content)
        assertEquals("grounder", grounded["method"]!!.jsonPrimitive.content)

        // Without query, Rust `JniHostEyes::controls` expects a JSON array of CoreControl.
        val controls = eyes.handleCall("eyes.find_targets", JsonObject(emptyMap())).jsonArray
        assertEquals(1, controls.size)
        assertEquals("Continue", controls[0].jsonObject["name"]!!.jsonPrimitive.content)
        assertFalse(controls[0].jsonObject["password"]!!.jsonPrimitive.boolean)

        // eyes.glance must return `bytes_b64` matching host_impl.rs.
        val glance = eyes.handleCall("eyes.glance", JsonObject(emptyMap())).jsonObject
        assertNotNull(glance["bytes_b64"]!!.jsonPrimitive.contentOrNull)
    }

    @Test
    fun handsRunProgramReportsHonestCapabilityErrorOnStandardAndExecutesWhenReady() {
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = sampleObservation(emptyList())))
        val standardPlatform = FakeHandsPlatform(shellProvider = null)
        val standardHands = AndroidHostHands(eyes, standardPlatform)
        val standardRes = standardHands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "c1")
                put("tool", "run_program")
                put("work", buildJsonObject {
                    put("kind", "program")
                    put("request", buildJsonObject { put("source", "id") })
                })
            },
        ).jsonObject
        val stdAnswer = standardRes["answer"]!!.jsonObject
        assertEquals("problem", stdAnswer["status"]!!.jsonPrimitive.content)
        assertEquals("capability_unavailable", stdAnswer["code"]!!.jsonPrimitive.content)
        val problemMsg = stdAnswer["problem"]!!.jsonPrimitive.content
        assertTrue(problemMsg.contains("SGT Bridge"))
        assertTrue(problemMsg.contains("Shizuku"))
        assertTrue(problemMsg.contains("root"))

        val privPlatform = FakeHandsPlatform(
            shellProvider = "shizuku_shell",
            shellResult = ShellCommandStatus(true, "ok", "ok", stdout = "uid=2000\n", exitCode = 0, providerId = "shizuku_shell"),
        )
        val privHands = AndroidHostHands(eyes, privPlatform)
        val privRes = privHands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "c2")
                put("tool", "run_program")
                put("work", buildJsonObject {
                    put("kind", "program")
                    put("request", buildJsonObject { put("source", "id") })
                })
            },
        ).jsonObject
        val privAnswer = privRes["answer"]!!.jsonObject
        assertEquals("done", privAnswer["status"]!!.jsonPrimitive.content)
        assertEquals("uid=2000\n", privAnswer["stdout"]!!.jsonPrimitive.content)
        assertEquals("shizuku_shell", privAnswer["provider"]!!.jsonPrimitive.content)
    }

    @Test
    fun handsOpenUrlRefusesUnsafeSchemesAndAcceptsHttp() {
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = sampleObservation(emptyList())))
        val platform = FakeHandsPlatform()
        val hands = AndroidHostHands(eyes, platform)

        for (bad in listOf("javascript:alert(1)", "file:///etc/passwd", "intent://foo", "content://bar")) {
            val res = hands.handleCall(
                "hands.execute",
                buildJsonObject {
                    put("call", "u-bad")
                    put("tool", "open_url")
                    put("include_view", false)
                    put("work", buildJsonObject { put("kind", "open_url"); put("url", bad) })
                },
            ).jsonObject["answer"]!!.jsonObject
            assertEquals("problem", res["status"]!!.jsonPrimitive.content)
            assertEquals("unsupported_url_scheme", res["code"]!!.jsonPrimitive.content)
        }
        assertTrue(platform.openedUrls.isEmpty())

        val okRes = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "u-ok")
                put("tool", "open_url")
                put("include_view", false)
                put("work", buildJsonObject { put("kind", "open_url"); put("url", "https://example.com") })
            },
        ).jsonObject
        assertEquals("done", okRes["answer"]!!.jsonObject["status"]!!.jsonPrimitive.content)
        assertTrue(okRes["new_tab"]!!.jsonPrimitive.boolean)
        assertEquals(listOf("https://example.com"), platform.openedUrls)
    }

    @Test
    fun handsStepsPopulateResolvedTargetsAndRejectPreviouslyRejectedControl() {
        val el = element(
            id = 3,
            role = "button",
            label = "Open Item",
            viewId = "com.example:id/item_btn",
            bounds = TargetBounds(100, 300, 500, 420),
        )
        val obs = sampleObservation(listOf(el))
        val eyes = AndroidHostEyes(
            FakeEyesPlatform(
                observation = obs,
                cdpPage = CdpPageSnapshot("Open Item", "https://example.com/list", false),
            ),
        )
        val platform = FakeHandsPlatform(observation = obs)
        val hands = AndroidHostHands(eyes, platform)

        val okReport = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "s1")
                put("tool", "act")
                put("work", buildJsonObject {
                    put("kind", "steps")
                    put("plan", buildJsonObject {
                        put("steps", buildJsonArray {
                            add(buildJsonObject {
                                put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                                put("target", buildJsonObject { put("name", "Open Item") })
                                put("optional", false)
                            })
                        })
                    })
                })
            },
        ).jsonObject
        assertEquals("done", okReport["answer"]!!.jsonObject["status"]!!.jsonPrimitive.content)
        val resolved = okReport["resolved_targets"]!!.jsonArray
        assertEquals(1, resolved.size)
        assertEquals("Open Item", resolved[0].jsonObject["name"]!!.jsonPrimitive.content)
        assertEquals("com.example:id/item_btn", resolved[0].jsonObject["mark"]!!.jsonPrimitive.content)
        assertEquals("name", resolved[0].jsonObject["method"]!!.jsonPrimitive.content)
        assertEquals("https://example.com/list", okReport["from_url"]!!.jsonPrimitive.content)
        assertEquals(listOf(3), platform.clickedNodes)

        val rejectedReport = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "s2")
                put("tool", "act")
                put("rejected_targets", buildJsonArray {
                    add(
                        controlCoreJson.encodeToJsonElement(
                            CoreRejectedTarget.serializer(),
                            CoreRejectedTarget(
                                fromUrl = "https://example.com/list",
                                resolvedName = "Open Item",
                                resolvedKind = "button",
                                mark = "com.example:id/item_btn",
                                area = CoreArea(100, 300, 400, 120),
                                reason = "wrong item",
                            ),
                        ),
                    )
                })
                put("work", buildJsonObject {
                    put("kind", "steps")
                    put("plan", buildJsonObject {
                        put("steps", buildJsonArray {
                            add(buildJsonObject {
                                put("action", buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) })
                                put("target", buildJsonObject { put("name", "Open Item") })
                                put("optional", false)
                            })
                        })
                    })
                })
            },
        ).jsonObject
        val step0 = rejectedReport["answer"]!!.jsonObject["steps"]!!.jsonArray[0].jsonObject
        assertFalse(step0["ok"]!!.jsonPrimitive.boolean)
        assertEquals("target_rejected", step0["code"]!!.jsonPrimitive.content)
        assertEquals(1, platform.clickedNodes.size)
    }

    @Test
    fun handsScrollToScrollsUntilTargetTextIsVisibleAndRespectsProtectedCheckpointAndRetire() {
        var scrollCalls = 0
        val eyesPlatform = FakeEyesPlatform(observation = sampleObservation(emptyList()))
        val eyes = AndroidHostEyes(eyesPlatform)
        val platform = FakeHandsPlatform(
            observation = sampleObservation(
                listOf(element(id = 10, role = "scroll_container", actions = setOf("scroll_forward"), bounds = TargetBounds(0, 0, 1080, 2000))),
            ),
            onScroll = { _, _ ->
                scrollCalls += 1
                if (scrollCalls == 2) {
                    eyesPlatform.observation = sampleObservation(
                        listOf(element(id = 11, label = "Target footer reached", bounds = TargetBounds(0, 800, 1080, 900))),
                    )
                }
                true
            },
        )
        val hands = AndroidHostHands(eyes, platform)
        val scrollRes = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "scr-1")
                put("tool", "act")
                put("include_view", false)
                put("work", buildJsonObject {
                    put("kind", "steps")
                    put("plan", buildJsonObject {
                        put("steps", buildJsonArray {
                            add(buildJsonObject {
                                put("action", buildJsonObject { put("kind", "scroll_to"); put("words", "Target footer reached") })
                                put("target", JsonObject(emptyMap()))
                                put("optional", false)
                            })
                        })
                    })
                })
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("done", scrollRes["status"]!!.jsonPrimitive.content)
        assertEquals(2, scrollCalls)

        platform.allowed = false
        val blocked = hands.handleCall(
            "hands.execute",
            buildJsonObject {
                put("call", "blk-1")
                put("tool", "act")
                put("work", buildJsonObject { put("kind", "open_url"); put("url", "https://example.com") })
            },
        ).jsonObject["answer"]!!.jsonObject
        assertEquals("os_owned_confirmation", blocked["code"]!!.jsonPrimitive.content)

        hands.handleCall("hands.retire", buildJsonObject { put("reason", "user_spoke") })
        val takenOver = hands.handleCall("hands.taken_over", JsonObject(emptyMap())).jsonObject
        assertEquals("user_spoke", takenOver["reason"]!!.jsonPrimitive.content)
    }

    @Test
    fun handsPlaybackAndSystemAndDispatcherContainmentAndEventsWork() {
        val playbackSink = FakePlaybackSink()
        val orbEvents = mutableListOf<String>()
        val stageEvents = mutableListOf<String>()
        val orbAudio = AndroidHostOrbAudio(
            playback = playbackSink,
            uiSink = object : OrbAudioUiSink {
                override fun onOrbState(state: String, caption: String?, iconOverride: String?) {
                    orbEvents += "state:$state:${caption.orEmpty()}"
                }
                override fun onSoundLevel(level: Float) { orbEvents += "level:$level" }
                override fun onRestoreHome() { orbEvents += "home" }
                override fun onSetupNotice(message: String) { orbEvents += "notice:$message" }
            },
        )
        val stage = AndroidHostStage(
            object : StageStateSink {
                override fun onCaption(input: String?, output: String?) { stageEvents += "caption:${output.orEmpty()}" }
                override fun onResult(summary: String?, payload: JsonObject) { stageEvents += "result:${summary.orEmpty()}" }
                override fun onJobState(label: String?, active: Boolean) { stageEvents += "job:${label.orEmpty()}:$active" }
                override fun onWatching(watching: Boolean) { stageEvents += "watching:$watching" }
                override fun onClear(ids: List<String>) { stageEvents += "clear" }
                override fun onSessionEvent(event: JsonObject) { stageEvents += "event" }
                override fun onUserNotice(level: String, message: String) { stageEvents += "notify:$level:$message" }
            },
        )
        val eyes = AndroidHostEyes(FakeEyesPlatform(observation = sampleObservation(emptyList())))
        val handsPlatform = FakeHandsPlatform()
        val hands = AndroidHostHands(eyes, handsPlatform)
        val transport = AndroidHostTransport(OkHttpClient())
        val dispatcher = AndroidControlHostDispatcher(eyes, hands, transport, orbAudio, stage)

        // Unknown op must be caught and encoded as ok=false instead of throwing across JNI.
        val errBytes = dispatcher.callHost("bogus.op", "{}".toByteArray(), null)
        val errJson = controlCoreJson.parseToJsonElement(errBytes.toString(Charsets.UTF_8)).jsonObject
        assertFalse(errJson["ok"]!!.jsonPrimitive.boolean)
        assertNotNull(errJson["error"]!!.jsonPrimitive.contentOrNull)

        // Playback routing.
        handsPlatform.musicActive = true
        handsPlatform.onMediaDispatch = { action, _ ->
            if (action == "pause") handsPlatform.musicActive = false
            buildJsonObject { put("ok", true); put("action", action); put("dispatched", true) }
        }
        val playBytes = dispatcher.callHost(
            "hands.execute",
            buildJsonObject {
                put("call", "p1")
                put("tool", "playback")
                put("include_view", false)
                put("work", buildJsonObject { put("kind", "playback"); put("action", "pause") })
            }.toString().toByteArray(),
            null,
        )
        val playJson = controlCoreJson.parseToJsonElement(playBytes.toString(Charsets.UTF_8)).jsonObject
        assertTrue(playJson["ok"]!!.jsonPrimitive.boolean)
        assertEquals(listOf("pause"), handsPlatform.mediaActions)

        // Audio raw + base64 JSON + hush + speaking query.
        dispatcher.emitEvent("audio.speak_pcm", byteArrayOf(1, 2, 3, 4))
        val b64 = Base64.getEncoder().encodeToString(byteArrayOf(5, 6))
        dispatcher.emitEvent("audio.speak_pcm", """{"pcm16_b64":"$b64"}""".toByteArray())
        assertEquals(2, playbackSink.chunks.size)
        val speaking = controlCoreJson.parseToJsonElement(
            dispatcher.callHost("audio.is_speaking", "{}".toByteArray(), null).toString(Charsets.UTF_8),
        ).jsonObject["result"]!!.jsonObject["speaking"]!!.jsonPrimitive.boolean
        assertTrue(speaking)
        dispatcher.emitEvent("audio.hush_speech", ByteArray(0))
        assertEquals(1, playbackSink.stops)

        // Orb & stage events matching protocol.rs::ops.
        dispatcher.emitEvent("orb.set_state", """{"state":"working","caption":"Busy"}""".toByteArray())
        dispatcher.emitEvent("orb.set_sound_level", """{"level":0.6}""".toByteArray())
        dispatcher.emitEvent("orb.restore_home", ByteArray(0))
        dispatcher.emitEvent("stage.show_say", """{"text":"Hello"}""".toByteArray())
        val summary = controlCoreJson.parseToJsonElement(
            dispatcher.callHost("stage.active_summary", "{}".toByteArray(), null).toString(Charsets.UTF_8),
        ).jsonObject["result"]!!.jsonObject["summary"]!!.jsonPrimitive.content
        assertEquals("Hello", summary)
        assertTrue(orbEvents.contains("state:working:Busy"))
        assertTrue(orbEvents.contains("home"))
        assertTrue(stageEvents.contains("caption:Hello"))
        dispatcher.emitEvent("runtime.notify_failure", """{"level":"error","message":"boom"}""".toByteArray())
        assertTrue(stageEvents.contains("notify:error:boom"))
        val noticeRes = controlCoreJson.parseToJsonElement(
            dispatcher.callHost("audio.setup_notice", "{}".toByteArray(), null).toString(Charsets.UTF_8),
        ).jsonObject
        assertTrue(noticeRes["ok"]!!.jsonPrimitive.boolean)

        // SSE thought filtering.
        val sse = """{"candidates":[{"content":{"parts":[{"text":"hmm","thought":true},{"text":"answer"}]}}]}"""
        assertEquals("answer", extractSseTextDelta(sse))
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

    private fun element(
        id: Int,
        role: String = "text",
        label: String? = null,
        value: String? = null,
        hint: String? = null,
        state: String? = null,
        viewId: String? = null,
        actions: Set<String> = setOf("click"),
        isProtected: Boolean = false,
        bounds: TargetBounds,
    ): AccessibilityElement = AccessibilityElement(
        id = id,
        role = role,
        label = label,
        value = value,
        hint = hint,
        stateDescription = state,
        viewId = viewId,
        packageName = "com.example",
        className = "android.widget.View",
        bounds = bounds,
        actions = actions,
        enabled = true,
        visible = true,
        focused = false,
        selected = false,
        checked = null,
        isProtected = isProtected,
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
