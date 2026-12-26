package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Deterministic regression tests for Wave F3 follow-up review finding #9
 * using the exact serialized `Work::Playback` shape from
 * `native/control_core/src/jni_bridge/protocol.rs:358-362`.
 */
class AndroidHostPlaybackRegressionTest {

    @Test
    fun playbackHonorsPlayerSelectorBeforeDispatchingGlobalMediaKeys() {
        val platform = FakeHandsPlatform(observation = emptyObservation())
        platform.musicActive = true
        val hands = AndroidHostHands(AndroidHostEyes(FakeEyesPlatform(observation = emptyObservation())), platform)

        val unavailableAns = hands.handleCall("hands.execute", playbackReq("pause", "com.example.other"))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", unavailableAns["status"]!!.jsonPrimitive.content)
        assertEquals("targeted_player_unavailable", unavailableAns["code"]!!.jsonPrimitive.content)
        assertFalse(unavailableAns["dispatched"]!!.jsonPrimitive.boolean)
        assertFalse(unavailableAns["verified"]!!.jsonPrimitive.boolean)
        assertTrue(platform.mediaActions.isEmpty())

        platform.targetablePlayersProvider = { listOf(PlaybackPlayerState("com.example.active", playing = true)) }
        val nonMatchAns = hands.handleCall("hands.execute", playbackReq("pause", "com.example.other"))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", nonMatchAns["status"]!!.jsonPrimitive.content)
        assertEquals("player_not_matched", nonMatchAns["code"]!!.jsonPrimitive.content)
        assertFalse(nonMatchAns["dispatched"]!!.jsonPrimitive.boolean)
        assertFalse(nonMatchAns["verified"]!!.jsonPrimitive.boolean)
        assertTrue(platform.mediaActions.isEmpty())
        assertTrue(platform.targetedPlaybackActions.isEmpty())

        var activePlaying = true
        platform.targetablePlayersProvider = { listOf(PlaybackPlayerState("com.example.active", playing = activePlaying)) }
        platform.onTargetableControl = { _, action ->
            if (action == "pause") activePlaying = false
            buildJsonObject { put("ok", true) }
        }
        val matchedAns = hands.handleCall("hands.execute", playbackReq("pause", "com.example.active"))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("done", matchedAns["status"]!!.jsonPrimitive.content)
        assertTrue(matchedAns["dispatched"]!!.jsonPrimitive.boolean)
        assertTrue(matchedAns["verified"]!!.jsonPrimitive.boolean)
        assertFalse(matchedAns["playing"]!!.jsonPrimitive.boolean)
        assertTrue(platform.mediaActions.isEmpty())
        assertEquals(listOf("com.example.active" to "pause"), platform.targetedPlaybackActions)

        platform.targetablePlayersProvider = null
        val targetedStatus = hands.handleCall("hands.execute", playbackReq("status", "com.example.other"))
            .jsonObject["answer"]!!.jsonObject
        assertEquals("problem", targetedStatus["status"]!!.jsonPrimitive.content)
        assertEquals("targeted_player_unavailable", targetedStatus["code"]!!.jsonPrimitive.content)
        assertFalse(targetedStatus["verified"]!!.jsonPrimitive.boolean)
    }

    @Test
    fun playbackDistinguishesDispatchFromVerificationForPauseResumeNextAndStatus() = runBlocking {
        val clock = AtomicLong(0L)
        val platform = FakeHandsPlatform(observation = emptyObservation())
        val system = AndroidHostHandsSystem(
            AndroidHostEyes(FakeEyesPlatform(observation = emptyObservation())),
            platform,
            playbackVerifyTimeoutMs = 100L,
            playbackVerifyPollMs = 10L,
            clockMs = { clock.getAndAdd(60L) },
        )

        platform.musicActive = true
        val pauseUnchanged = system.executePlayback("pause", null, null)
        assertEquals("problem", pauseUnchanged["status"]!!.jsonPrimitive.content)
        assertEquals("playback_state_unchanged", pauseUnchanged["code"]!!.jsonPrimitive.content)
        assertTrue(pauseUnchanged["dispatched"]!!.jsonPrimitive.boolean)
        assertFalse(pauseUnchanged["verified"]!!.jsonPrimitive.boolean)
        assertTrue(pauseUnchanged["playing"]!!.jsonPrimitive.boolean)

        clock.set(0L)
        platform.musicActive = false
        for (act in listOf("resume", "play")) {
            val res = system.executePlayback(act, null, null)
            assertEquals("problem", res["status"]!!.jsonPrimitive.content)
            assertEquals("playback_state_unchanged", res["code"]!!.jsonPrimitive.content)
            assertTrue(res["dispatched"]!!.jsonPrimitive.boolean)
            assertFalse(res["verified"]!!.jsonPrimitive.boolean)
        }

        clock.set(0L)
        platform.musicActive = true
        platform.onMediaDispatch = { action, _ ->
            if (action == "pause") platform.musicActive = false
            buildJsonObject { put("ok", true); put("action", action); put("dispatched", true) }
        }
        val pauseOk = system.executePlayback("pause", null, null)
        assertEquals("done", pauseOk["status"]!!.jsonPrimitive.content)
        assertTrue(pauseOk["dispatched"]!!.jsonPrimitive.boolean)
        assertTrue(pauseOk["verified"]!!.jsonPrimitive.boolean)
        assertFalse(pauseOk["playing"]!!.jsonPrimitive.boolean)

        platform.mediaActions.clear()
        val alreadyPaused = system.executePlayback("pause", null, null)
        assertEquals("done", alreadyPaused["status"]!!.jsonPrimitive.content)
        assertFalse(alreadyPaused["dispatched"]!!.jsonPrimitive.boolean)
        assertTrue(alreadyPaused["verified"]!!.jsonPrimitive.boolean)
        assertFalse(alreadyPaused["playing"]!!.jsonPrimitive.boolean)
        assertTrue(platform.mediaActions.isEmpty())

        platform.onMediaDispatch = { action, _ ->
            buildJsonObject { put("ok", true); put("action", action); put("dispatched", true) }
        }
        val unverifiedSkip = system.executePlayback("next", null, null)
        assertEquals("problem", unverifiedSkip["status"]!!.jsonPrimitive.content)
        assertEquals("unverified", unverifiedSkip["code"]!!.jsonPrimitive.content)
        assertTrue(unverifiedSkip["dispatched"]!!.jsonPrimitive.boolean)
        assertFalse(unverifiedSkip["verified"]!!.jsonPrimitive.boolean)

        platform.onMediaDispatch = { action, _ ->
            buildJsonObject { put("ok", true); put("action", action); put("dispatched", true); put("track_changed", true) }
        }
        val verifiedSkip = system.executePlayback("next", null, null)
        assertEquals("done", verifiedSkip["status"]!!.jsonPrimitive.content)
        assertTrue(verifiedSkip["dispatched"]!!.jsonPrimitive.boolean)
        assertTrue(verifiedSkip["verified"]!!.jsonPrimitive.boolean)

        platform.musicActive = true
        val statusRes = system.executePlayback("status", null, null)
        assertEquals("done", statusRes["status"]!!.jsonPrimitive.content)
        assertFalse(statusRes["dispatched"]!!.jsonPrimitive.boolean)
        assertTrue(statusRes["verified"]!!.jsonPrimitive.boolean)
        assertTrue(statusRes["playing"]!!.jsonPrimitive.boolean)
    }

    private fun playbackReq(action: String, player: String?) = buildJsonObject {
        put("call", "pb-1")
        put("tool", "playback")
        put("include_view", false)
        put("work", buildJsonObject {
            put("kind", "playback")
            put("action", action)
            if (player != null) put("player", player) else put("player", JsonNull)
        })
    }

    private fun emptyObservation() = AccessibilityObservation(
        generation = 1L,
        observedAtMs = 100L,
        displayRotation = 0,
        densityDpi = 420,
        windows = listOf(
            AccessibilityWindowSnapshot(1, 0, 1, "application", "Player", "com.example.app", active = true, focused = true, bounds = TargetBounds(0, 0, 1080, 2400)),
        ),
        elements = emptyList(),
        truncated = false,
    )
}
