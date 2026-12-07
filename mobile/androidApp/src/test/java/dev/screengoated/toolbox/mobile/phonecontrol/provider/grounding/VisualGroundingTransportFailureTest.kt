package dev.screengoated.toolbox.mobile.phonecontrol.provider.grounding

import java.io.IOException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VisualGroundingTransportFailureTest {
    @Test
    fun authFailure_surfacesConfigureKeyStep() {
        // VisionApiClientGemini maps HTTP 401 to this message.
        val failure = groundingTransportFailure(IOException("INVALID_API_KEY:google"))
        assertEquals("capability_unavailable", failure.code)
        assertFalse(failure.retryable)
        assertEquals("configure_gemini_api_key", failure.requiredUserStep)

        val rejected = groundingTransportFailure(IOException("Gemini vision request HTTP 400 INVALID_ARGUMENT: API key not valid."))
        assertEquals("configure_gemini_api_key", rejected.requiredUserStep)

        // A 403 refuses this request, not the key (Windows: only 401 or the key's own words).
        val forbidden = groundingTransportFailure(IOException("Gemini vision request HTTP 403 PERMISSION_DENIED: denied"))
        assertEquals("vision_grounding_failed", forbidden.code)
        assertNull(forbidden.requiredUserStep)
    }

    @Test
    fun rateLimit_isTypedAndRetryable() {
        val failure = groundingTransportFailure(IOException("Gemini vision request HTTP 429 RESOURCE_EXHAUSTED: Resource exhausted"))
        assertEquals("rate_limited", failure.code)
        assertTrue(failure.retryable)
        assertNull(failure.requiredUserStep)
    }

    @Test
    fun otherTransportFailure_keepsDetail() {
        val failure = groundingTransportFailure(IOException("connection reset"))
        assertEquals("vision_grounding_failed", failure.code)
        assertTrue(failure.retryable)
        assertTrue(failure.message.contains("connection reset"))
    }
}
