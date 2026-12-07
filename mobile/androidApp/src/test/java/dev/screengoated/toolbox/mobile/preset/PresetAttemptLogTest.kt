package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.failure.UserFailure
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

/** Mirrors the Windows `attempt_log.rs` tests. */
class PresetAttemptLogTest {
    private fun failure(raw: String, provider: String, model: String): UserFailure =
        UserFailure.fromText(raw).at(provider, model)

    @Test
    fun `the chosen model's own cause wins over the last fallback`() {
        val log = PresetAttemptLog("chosen")
        log.record("chosen", failure("INVALID_API_KEY:gemini", "google", "Flash"))
        log.record("fallback", failure("Groq API HTTP 503: over capacity", "groq", "Llama"))
        val reported = log.reported()!!
        assertEquals(FailureKind.INVALID_KEY, reported.kind)
        assertEquals("Invalid Gemini API key!", reported.text("en").first)
    }

    @Test
    fun `an unclassified chosen cause yields to an actionable one`() {
        val log = PresetAttemptLog("chosen")
        log.record("chosen", failure("socket closed oddly", "google", "Flash"))
        log.record("first", failure("NO_API_KEY:openrouter", "openrouter", "A"))
        log.record("second", failure("request timed out", "groq", "B"))
        assertEquals(FailureKind.MISSING_KEY, log.reported()!!.kind)

        val tie = PresetAttemptLog("chosen")
        tie.record("other", failure("request timed out", "groq", "B"))
        tie.record("last", failure("Gemini API HTTP 503", "google", "C"))
        assertEquals("B", tie.reported()!!.model)
    }

    @Test
    fun `an empty log reports nothing`() {
        assertNull(PresetAttemptLog("chosen").reported())
    }

    @Test
    fun `a step failure keeps its chosen cause over its error text`() {
        val chosen = failure("NO_API_KEY:openrouter", "openrouter", "A")
        val step = PresetStepFailure(chosen, IllegalStateException("request timed out"))
        assertSame(chosen, presetUserFailure(step))
        assertEquals("request timed out", step.message)
        assertEquals(FailureKind.TIMEOUT, presetUserFailure(IllegalStateException("request timed out")).kind)
    }
}
