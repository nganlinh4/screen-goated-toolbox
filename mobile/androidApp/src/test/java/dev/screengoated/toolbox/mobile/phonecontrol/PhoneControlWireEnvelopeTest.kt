package dev.screengoated.toolbox.mobile.phonecontrol

import dev.screengoated.toolbox.mobile.phonecontrol.capability.CapabilityState
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.InputInjectionEvidence
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlResultEnvelope
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.RequiredUserStep
import dev.screengoated.toolbox.mobile.phonecontrol.result.ResultScope
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneControlWireEnvelopeTest {
    @Test
    fun `target and result wire envelopes cover every fixture field`() {
        val fixture = PhoneControlAuthorityFixture.load()
        val target = PhoneControlTargetIdentity(
            snapshotGeneration = 31,
            displayId = 0,
            windowId = 7,
            packageOrSurface = "dev.example",
            nodeOrDocumentIdentity = "root/2/1",
            bounds = TargetBounds(10, 20, 110, 220),
            observationTimestampMs = 9_000,
        )
        val targetJson = target.toWireJson()
        val minimumTargetFields = fixture.root
            .getValue("targetIdentity")
            .jsonObject
            .getValue("minimumFields")
            .jsonArray
            .map { it.jsonPrimitive.content }
        assertTrue(targetJson.keys.containsAll(minimumTargetFields))

        val result = PhoneControlResultEnvelope(
            code = "stale_target",
            capability = "ui.pointer_action",
            requestedTool = "click_target",
            turnId = 12,
            jobId = "job-12",
            provider = "accessibility",
            providerState = CapabilityState.READY,
            observationGeneration = 31,
            effect = EffectCertainty.PROVEN_NO_EFFECT,
            snapshotInvalidated = true,
            retryable = true,
            requiredUserStep = RequiredUserStep("observe_again"),
            freshObservationRequired = true,
            scope = ResultScope(displayId = 0, userId = 10, surface = "window:7"),
            target = target,
        ).toWireJson()
        val typedResult = fixture.root.getValue("typedResult").jsonObject
        val required = typedResult.getValue("requiredFields").jsonArray
            .map { it.jsonPrimitive.content }
        val conditional = typedResult.getValue("conditionalFields").jsonArray
            .map { it.jsonPrimitive.content }
        assertTrue(result.keys.containsAll(required))
        assertTrue(result.keys.containsAll(conditional))
        assertEquals(false, result.getValue("effect_may_have_occurred").jsonPrimitive.boolean)
        assertEquals(false, result.getValue("effect_verified").jsonPrimitive.boolean)
        assertEquals(false, result.getValue("executed").jsonPrimitive.boolean)
        assertEquals("click_target", result.getValue("requested_tool").jsonPrimitive.content)
    }

    @Test
    fun `effect certainty preserves verified maybe no-effect and unknown states`() {
        assertEquals(
            EffectCertainty.VERIFIED,
            EffectCertainty.fromSignals(
                effectVerified = true,
                effectMayHaveOccurred = false,
            ),
        )
        assertEquals(
            EffectCertainty.MAY_HAVE_OCCURRED,
            EffectCertainty.fromSignals(dispatchOk = true, executed = false),
        )
        assertEquals(
            EffectCertainty.PROVEN_NO_EFFECT,
            EffectCertainty.fromSignals(
                inputInjection = InputInjectionEvidence(
                    requested = 3,
                    inserted = 0,
                    fullyInserted = false,
                ),
            ),
        )
        assertEquals(EffectCertainty.UNKNOWN, EffectCertainty.fromSignals())
        assertEquals(
            EffectCertainty.MAY_HAVE_OCCURRED,
            EffectCertainty.UNKNOWN.afterDispatch(mutating = true),
        )
        assertEquals(
            EffectCertainty.UNKNOWN,
            EffectCertainty.UNKNOWN.afterDispatch(mutating = false),
        )
        assertNull(EffectCertainty.MAY_HAVE_OCCURRED.executed)
        assertFalse(EffectCertainty.PROVEN_NO_EFFECT.effectVerified)
        assertTrue(EffectCertainty.VERIFIED.effectVerified)
    }
}
