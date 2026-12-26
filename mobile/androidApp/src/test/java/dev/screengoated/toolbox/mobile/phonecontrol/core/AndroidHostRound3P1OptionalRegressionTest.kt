package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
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

class AndroidHostRound3P1OptionalRegressionTest {
    private val field = sampleEl(
        id = 5, role = "text_field", label = "Box", pkg = "com.target.app",
        focused = true, actions = setOf("click", "fill"),
    )
    private val toggle = sampleEl(
        id = 6, role = "switch", label = "Flag", pkg = "com.target.app",
        checked = false, actions = setOf("click", "toggle"), bounds = TargetBounds(10, 400, 200, 480),
    )
    private val obs = sampleObs("com.target.app", "Workspace", listOf(field, toggle))
    private val eyes = AndroidHostEyes(FakeEyesPlatform(obs))
    private val typeStep = planStep(buildJsonObject { put("kind", "type"); put("text", "after"); put("replace", false) })
    private val pointStep = planStep(
        buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
        buildJsonObject { put("point", buildJsonArray { add(500); add(500) }) },
        optional = true,
    )

    @Test
    fun finding4_optionalVetDenialStopsPlanAndSkipsDependentType() {
        val platform = Round3Platform(obs)
        val hands = AndroidHostHands(
            eyes, platform,
            vetResolvedTarget = { ResolvedTargetVetOutcome.Denied("wrong target", doubted = true) },
        )
        noteShown(hands, eyes)
        val ans = executeHands(hands, gen = 1L, call = "f4-deny", work = stepsWork(pointStep, typeStep))
        assertEquals("problem", ans.coreStatus())
        assertEquals(1, ans["steps"]!!.jsonArray.size)
        assertEquals("wrong_target", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())
    }

    @Test
    fun finding4_optionalVetUnavailableStopsPlanAndSkipsDependentType() {
        val platform = Round3Platform(obs)
        val hands = AndroidHostHands(
            eyes, platform,
            vetResolvedTarget = { ResolvedTargetVetOutcome.Unavailable("bridge offline") },
        )
        noteShown(hands, eyes)
        val ans = executeHands(hands, gen = 1L, call = "f4-unavail", work = stepsWork(pointStep, typeStep), changesState = true)
        assertEquals("problem", ans.coreStatus())
        assertEquals(1, ans["steps"]!!.jsonArray.size)
        assertEquals("vet_unavailable", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())
    }

    @Test
    fun finding4_optionalStaleTargetStopsPlanAndSkipsDependentType() {
        val platform = Round3Platform(obs)
        val beforeFrame = EyesCapturedFrame(
            CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1), byteArrayOf(1),
            ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { 0 }, visualRevision = 1L,
        )
        val afterFrame = EyesCapturedFrame(
            CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1), byteArrayOf(2),
            ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT) { 180.toByte() }, visualRevision = 2L,
        )
        var calls = 0
        val staleEyes = AndroidHostEyes(FakeEyesPlatform(obs, onCapture = { if (++calls == 1) beforeFrame else afterFrame }))
        val hands = AndroidHostHands(staleEyes, platform)
        noteShown(hands, staleEyes)
        val staleStep = planStep(
            buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
            buildJsonObject { put("id", 6); put("name", "Flag") },
            optional = true,
        )
        val ans = executeHands(hands, gen = 1L, call = "f4-stale", work = stepsWork(staleStep, typeStep))
        assertEquals("problem", ans.coreStatus())
        assertEquals(1, ans["steps"]!!.jsonArray.size)
        assertEquals("stale_target", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())
    }

    @Test
    fun finding4_optionalWrongForegroundAppStopsPlanAndSkipsDependentType() {
        val platform = Round3Platform(obs)
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val ans = executeHands(
            hands, gen = 1L, call = "f4-app",
            work = stepsWork(
                planStep(buildJsonObject { put("kind", "type"); put("text", "x"); put("replace", false) }, optional = true),
                typeStep,
            ),
            app = "com.other.expected",
        )
        assertEquals("problem", ans.coreStatus())
        assertEquals(1, ans["steps"]!!.jsonArray.size)
        assertEquals("wrong_foreground_app", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())
    }

    @Test
    fun finding4_optionalUnverifiedToggleStopsPlanAndSkipsDependentType() {
        val platform = Round3Platform(obs)
        val hands = AndroidHostHands(eyes, platform)
        noteShown(hands, eyes)
        val toggleStep = planStep(
            buildJsonObject { put("kind", "switch"); put("on", true) },
            buildJsonObject { put("id", 6); put("name", "Flag") },
            optional = true,
        )
        val ans = executeHands(hands, gen = 1L, call = "f4-toggle", work = stepsWork(toggleStep, typeStep))
        assertEquals("problem", ans.coreStatus())
        assertEquals(1, ans["steps"]!!.jsonArray.size)
        assertEquals("postcondition_not_verified", ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content)
        assertTrue(platform.typedCalls.isEmpty())
    }

    @Test
    fun finding4_optionalVetDenialStopsBatchPassAndSubsequentPasses() {
        val platform = Round3Platform(obs)
        val hands = AndroidHostHands(
            eyes, platform,
            vetResolvedTarget = { ResolvedTargetVetOutcome.Denied("wrong target", doubted = true) },
        )
        noteShown(hands, eyes)
        val batchWork = buildJsonObject {
            put("kind", "batch")
            put("batch", buildJsonObject {
                put("passes", buildJsonObject {
                    put("kind", "rows")
                    put("passes", buildJsonArray {
                        add(buildJsonObject { put("label", "r1"); put("steps", buildJsonArray { add(pointStep); add(typeStep) }) })
                        add(buildJsonObject { put("label", "r2"); put("steps", buildJsonArray { add(typeStep) }) })
                    })
                })
            })
        }
        val ans = executeHands(hands, gen = 1L, call = "f4-batch", tool = "batch", work = batchWork)
        assertEquals("problem", ans.coreStatus())
        assertEquals(1, ans["passes"]!!.jsonArray.size)
        assertEquals(1, ans["passes"]!!.jsonArray[0].jsonObject["result"]!!.jsonObject["steps"]!!.jsonArray.size)
        assertTrue(platform.typedCalls.isEmpty())
    }

    @Test
    fun finding4_optionalGenuineAbsenceSkipsAndRunsDependentStep() {
        val missPlatform = Round3Platform(obs)
        val missHands = AndroidHostHands(eyes, missPlatform)
        noteShown(missHands, eyes)
        val missingStep = planStep(
            buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
            buildJsonObject { put("name", "Nonexistent Control") },
            optional = true,
        )
        val missAns = executeHands(missHands, gen = 1L, call = "f4-miss", work = stepsWork(missingStep, typeStep))
        assertEquals("done", missAns.coreStatus())
        assertEquals(listOf("after"), missPlatform.typedCalls.map { it.first })

        val waitPlatform = Round3Platform(obs)
        val waitHands = AndroidHostHands(eyes, waitPlatform)
        noteShown(waitHands, eyes)
        val waitAbsent = planStep(
            buildJsonObject { put("kind", "wait_for"); put("seconds", 0) },
            buildJsonObject { put("name", "NeverAppears") },
            optional = true,
        )
        val waitAns = executeHands(waitHands, gen = 1L, call = "f4-wait", work = stepsWork(waitAbsent, typeStep))
        assertEquals("done", waitAns.coreStatus())
        assertEquals(listOf("after"), waitPlatform.typedCalls.map { it.first })
    }
}
