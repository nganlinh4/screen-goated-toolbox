package dev.screengoated.toolbox.mobile.phonecontrol.tools

import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialDecision
import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialEffect
import dev.screengoated.toolbox.mobile.phonecontrol.authorization.PhoneControlConsequentialAuthorization
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AccessibilityToolHandlersTest.Companion.jsonArgs
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AccessibilityToolHandlersTest.Companion.matchingGrid
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AccessibilityToolHandlersTest.Companion.observation
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AccessibilityToolHandlersTest.Companion.stringValue
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AccessibilityToolHandlersTest.Companion.target
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AccessibilityToolHandlersTest.FakeAccessibilityBackend
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ConsequentialCheckpointTest {
    @Test
    fun firstAttemptConfirmIsRefusedAsATerminalUserReplyBlocker() = runTest {
        val checkpoint = testConsequentialCheckpoint()
        checkpoint.userTurn(4, "buy the cheapest one")
        val backend = consequentialBackend()

        val refused = act(checkpoint, backend, turn = 4, confirm = true)

        assertEquals(USER_REPLY_REQUIRED, refused.response.stringValue("code"))
        assertEquals("proven_no_effect", refused.response.stringValue("effect_status"))
        assertEquals("true", refused.response.primitive("terminal_blocker"))
        assertEquals("blocked", refused.checkpointField("status"))
        assertFalse(refused.mutating)
        assertEquals(listOf(false), backend.actions.map { it.confirmed })
    }

    @Test
    fun unconfirmedRefusalRecordsABlockAndLeavesTheTurnOpen() = runTest {
        val checkpoint = testConsequentialCheckpoint()
        val backend = consequentialBackend()

        val refused = act(checkpoint, backend, turn = 4, confirm = false)

        assertEquals(CONFIRMATION_REQUIRED, refused.response.stringValue("code"))
        assertNull(refused.response["terminal_blocker"])
        assertEquals("4", refused.checkpointField("blocked_turn_id"))
        assertEquals("act", refused.checkpointField("route"))
        assertTrue(refused.response.stringValue("instruction").contains("wait for their reply"))
        assertEquals(listOf(false), backend.actions.map { it.confirmed })
    }

    @Test
    fun confirmAfterABlockWithoutAUserTurnIsRefused() = runTest {
        val checkpoint = testConsequentialCheckpoint()
        val backend = consequentialBackend()
        act(checkpoint, backend, turn = 4, confirm = false)
        checkpoint.turnStarted(5, 5)

        val sameTurn = act(checkpoint, backend, turn = 4, confirm = true)
        val silentTurn = act(checkpoint, backend, turn = 5, confirm = true)

        assertEquals(USER_REPLY_REQUIRED, sameTurn.response.stringValue("code"))
        assertEquals(USER_REPLY_REQUIRED, silentTurn.response.stringValue("code"))
        assertEquals("4", silentTurn.checkpointField("blocked_turn_id"))
        assertTrue(backend.actions.none { it.confirmed })
    }

    @Test
    fun confirmAfterABlockAndAUserTurnIsAdmittedOnceAndConsumesTheBlock() = runTest {
        val checkpoint = testConsequentialCheckpoint()
        val backend = consequentialBackend()
        act(checkpoint, backend, turn = 4, confirm = false)
        checkpoint.userTurn(5, "yes")
        backend.actionOutcomes += AccessibilityProviderResult.Success(OK_ACTION)

        val admitted = act(checkpoint, backend, turn = 5, confirm = true)
        val again = act(checkpoint, backend, turn = 5, confirm = true)

        assertEquals("ok", admitted.response.stringValue("code"))
        assertTrue(admitted.mutating)
        val receipt = admitted.response.getValue("consequential_checkpoint").jsonObject
        assertEquals("user_turn_after_block", receipt.getValue("basis").jsonPrimitive.content)
        assertEquals("4", receipt.getValue("blocked_turn_id").jsonPrimitive.content)
        assertEquals(USER_REPLY_REQUIRED, again.response.stringValue("code"))
        assertEquals(listOf(false, false, true, false), backend.actions.map { it.confirmed })
    }

    @Test
    fun requestContractQuorumAdmitsAFirstAttemptTheUserAskedFor() = runTest {
        val checkpoint = testConsequentialCheckpoint(
            modelIds = listOf("checker-a", "checker-b"),
            verdict = """{"authorized":true,"reason":"the user asked to buy it"}""",
        )
        checkpoint.userTurn(4, "buy it now")
        val backend = consequentialBackend()
        backend.actionOutcomes += AccessibilityProviderResult.Success(OK_ACTION)

        val admitted = act(checkpoint, backend, turn = 4, confirm = true)

        assertEquals("ok", admitted.response.stringValue("code"))
        val receipt = admitted.response.getValue("consequential_checkpoint").jsonObject
        assertEquals("request_contract", receipt.getValue("basis").jsonPrimitive.content)
        assertEquals(listOf(false, true), backend.actions.map { it.confirmed })
    }

    @Test
    fun pointerTapOnAConsequentialControlRefusesAndRecordsTheActBlock() = runTest {
        val checkpoint = testConsequentialCheckpoint()
        val observed = observation(generation = 30)
        val backend = FakeAccessibilityBackend(
            AccessibilityObservationFrame(observed, grid = matchingGrid(observed)),
        )
        backend.gestureOutcomes += consequentialRefusal()

        val tap = handleClickAt(JOB_4, jsonArgs("cell" to 5), checkpoint, backend)

        assertEquals(CONFIRMATION_REQUIRED, tap.response.stringValue("code"))
        assertEquals("proven_no_effect", tap.response.stringValue("effect_status"))
        assertEquals("click_at", tap.checkpointField("route"))
        assertTrue(tap.response.stringValue("instruction").contains("use act (verb click)"))
        assertFalse(tap.mutating)

        checkpoint.userTurn(5, "go ahead")
        backend.targets[8] = target(8, 30)
        backend.actionOutcomes += AccessibilityProviderResult.Success(OK_ACTION)
        val admitted = act(checkpoint, backend, turn = 5, confirm = true)
        assertEquals("ok", admitted.response.stringValue("code"))
    }

    @Test
    fun blocksSurviveTheReplyTurnButNotALaterUnrelatedGoal() = runTest {
        val checkpoint = testConsequentialCheckpoint()
        val effect = ConsequentialEffect(consequentialTarget(), "click", "act", confirm = false)
        checkpoint.refuse(4, effect)
        checkpoint.goalCompleted(4)
        checkpoint.userTurn(5, "yes")
        assertTrue(checkpoint.admit(5, effect.copy(confirm = true)) is ConsequentialDecision.Admitted)

        checkpoint.refuse(6, effect)
        checkpoint.goalCompleted(6)
        checkpoint.userTurn(7, "open my email instead")
        checkpoint.goalCompleted(7)
        checkpoint.userTurn(8, "something else")

        val unrelated = checkpoint.admit(8, effect.copy(confirm = true))
        assertEquals(USER_REPLY_REQUIRED, (unrelated as ConsequentialDecision.Refused).code)
    }

    @Test
    fun sameTurnBlockHoldsScriptAndKeysOnlyUntilTheNextUserTurn() = runTest {
        val checkpoint = testConsequentialCheckpoint()
        checkpoint.refuse(4, ConsequentialEffect(consequentialTarget(), "click", "act", confirm = false))

        assertNotNull(checkpoint.pending(4, "fixture.app"))
        assertNotNull(checkpoint.pending(4, packageOrSurface = null))
        assertNull(checkpoint.pending(4, "other.app"))
        assertEquals(PENDING, checkpoint.pending(4, null)?.code)
        checkpoint.userTurn(5, "hmm")
        assertNull(checkpoint.pending(5, null))
    }

    /** Every call first meets the provider's unadmitted refusal; queued outcomes answer an admitted dispatch. */
    private suspend fun act(
        checkpoint: PhoneControlConsequentialAuthorization,
        backend: FakeAccessibilityBackend,
        turn: Long,
        confirm: Boolean,
    ): PhoneControlToolExecution {
        backend.actionOutcomes.add(0, consequentialRefusal())
        return handleAct(
            PhoneControlToolJobContext(turn, "job-$turn-${backend.actions.size}", turn),
            jsonArgs("id" to 8, "verb" to "click", "confirm" to confirm),
            checkpoint,
            backend = backend,
        )
    }

    private fun consequentialBackend() = FakeAccessibilityBackend(
        AccessibilityObservationFrame(observation(16)),
    ).apply { targets[8] = target(8, 16) }

    private fun PhoneControlConsequentialAuthorization.userTurn(turn: Long, text: String) {
        turnStarted(turn, turn)
        userTranscriptUpdated(turn, text)
    }

    private fun PhoneControlToolExecution.checkpointField(name: String): String =
        response.getValue("consequential_checkpoint").jsonObject.getValue(name).jsonPrimitive.content

    private fun JsonObject.primitive(name: String): String? = get(name)?.jsonPrimitive?.content

    private companion object {
        const val CONFIRMATION_REQUIRED = "ERR_CONSEQUENTIAL_CONFIRMATION_REQUIRED"
        const val USER_REPLY_REQUIRED = "ERR_CONSEQUENTIAL_USER_REPLY_REQUIRED"
        const val PENDING = "ERR_CONSEQUENTIAL_CHECKPOINT_PENDING"
        val JOB_4 = PhoneControlToolJobContext(4, "job-pointer", 4)
        val OK_ACTION = AccessibilityActionOutcome(
            code = "ok",
            generation = 17,
            effect = EffectCertainty.MAY_HAVE_OCCURRED,
            snapshotInvalidated = true,
            freshObservationRequired = true,
        )
    }
}
