package dev.screengoated.toolbox.mobile.phonecontrol.tools

import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialEffect
import dev.screengoated.toolbox.mobile.phonecontrol.capability.CapabilityState
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.BrowserProviderOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.javascriptDialogParams
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.javascriptDialogReceipt
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserDialogToolHandlerTest {
    @Test
    fun registryMapsBrowserDialogToTheMutatingCdpHandler() {
        val spec = PhoneControlToolRegistry.byName.getValue("browser_dialog")

        assertEquals(PhoneControlHandler.BROWSER_DIALOG, spec.handler)
        assertTrue(spec.handler!!.mutating)
        assertEquals("browser_devtools", spec.capability)
        assertEquals(listOf("browser_cdp"), spec.providerIds)
    }

    @Test
    fun cdpParamsSendPromptTextOnlyWhenAccepting() {
        val accepted = javascriptDialogParams(accept = true, promptText = "Ada")
        val dismissed = javascriptDialogParams(accept = false, promptText = "Ada")

        assertEquals("true", accepted.value("accept"))
        assertEquals("Ada", accepted.value("promptText"))
        assertEquals("false", dismissed.value("accept"))
        assertNull(dismissed["promptText"])
        assertEquals("accepted", javascriptDialogReceipt(true, "Ada").value("dialog_action"))
        assertEquals("true", javascriptDialogReceipt(true, "Ada").value("prompt_text_sent"))
        assertEquals("dismissed", javascriptDialogReceipt(false, "Ada").value("dialog_action"))
        assertEquals("false", javascriptDialogReceipt(false, "Ada").value("prompt_text_sent"))
    }

    @Test
    fun answeredDialogReturnsTheTypedCdpReceipt() = runTest {
        val sent = mutableListOf<Pair<Boolean, String?>>()

        val execution = handleBrowserDialog(
            JOB,
            args(accept = true, promptText = "Ada"),
            testConsequentialCheckpoint(),
        ) { accept, prompt ->
            sent += accept to prompt
            answered(accept, prompt)
        }

        assertEquals(listOf(true to "Ada"), sent)
        assertEquals("ok", execution.response.value("code"))
        assertEquals("accepted", execution.response.value("dialog_action"))
        assertEquals("true", execution.response.value("effect_may_have_occurred"))
        assertTrue(execution.mutating)
    }

    @Test
    fun dismissIgnoresPromptTextAndInvalidArgumentsAreProvenNoEffect() = runTest {
        val sent = mutableListOf<Pair<Boolean, String?>>()
        val answer: suspend (Boolean, String?) -> BrowserProviderOutcome = { accept, prompt ->
            sent += accept to prompt
            answered(accept, prompt)
        }
        val checkpoint = testConsequentialCheckpoint()

        val dismissed = handleBrowserDialog(JOB, args(accept = false, promptText = "x".repeat(5_000)), checkpoint, answer)
        val missing = handleBrowserDialog(JOB, buildJsonObject {}, checkpoint, answer)
        val stringAccept = handleBrowserDialog(JOB, buildJsonObject { put("accept", "true") }, checkpoint, answer)
        val tooLong = handleBrowserDialog(JOB, args(accept = true, promptText = "x".repeat(4_097)), checkpoint, answer)

        assertEquals("dismissed", dismissed.response.value("dialog_action"))
        listOf(missing, stringAccept, tooLong).forEach { execution ->
            assertEquals("ERR_BROWSER_DIALOG_ARGUMENT", execution.response.value("code"))
            assertEquals("proven_no_effect", execution.response.value("effect_status"))
            assertEquals("false", execution.response.value("executed"))
            assertFalse(execution.mutating)
        }
        assertEquals(listOf(false to null), sent)
    }

    @Test
    fun sameTurnConsequentialBlockHoldsAcceptButNeverDismiss() = runTest {
        val checkpoint = testConsequentialCheckpoint()
        checkpoint.refuse(
            JOB.turnId,
            ConsequentialEffect(consequentialTarget(), "click", "act", confirm = false),
        )
        val sent = mutableListOf<Boolean>()
        val answer: suspend (Boolean, String?) -> BrowserProviderOutcome = { accept, prompt ->
            sent += accept
            answered(accept, prompt)
        }

        val held = handleBrowserDialog(JOB, args(accept = true), checkpoint, answer)
        val dismissed = handleBrowserDialog(JOB, args(accept = false), checkpoint, answer)

        assertEquals("ERR_CONSEQUENTIAL_CHECKPOINT_PENDING", held.response.value("code"))
        assertEquals("proven_no_effect", held.response.value("effect_status"))
        assertFalse(held.mutating)
        assertEquals("dismissed", dismissed.response.value("dialog_action"))
        assertEquals(listOf(false), sent)
    }

    private fun args(accept: Boolean, promptText: String? = null) = buildJsonObject {
        put("accept", accept)
        promptText?.let { put("prompt_text", it) }
    }

    private fun answered(accept: Boolean, promptText: String?) = BrowserProviderOutcome(
        code = "ok",
        state = CapabilityState.READY,
        providerId = "browser_cdp",
        data = javascriptDialogReceipt(accept, promptText),
        observationGeneration = 3,
        effect = EffectCertainty.MAY_HAVE_OCCURRED,
        snapshotInvalidated = true,
        retryable = false,
    )

    private fun JsonObject.value(name: String): String? = get(name)?.jsonPrimitive?.content

    private companion object {
        val JOB = PhoneControlToolJobContext(6, "job-dialog", 6)
    }
}
