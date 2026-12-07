package dev.screengoated.toolbox.mobile.service.tts

import dev.screengoated.toolbox.mobile.model.MobileTtsMethod
import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.failure.UserFailure
import dev.screengoated.toolbox.mobile.ui.i18n.UserFailureLocale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.UnknownHostException

/** Mirrors the Windows `failure_notice.rs` and `tts/failure.rs` tests. */
class TtsFailureNoticesTest {
    private fun failure(kind: FailureKind, provider: String) = UserFailure(kind, provider = provider)

    @Test
    fun `a queue failing for one cause shows one notice`() {
        val notices = TtsFailureNotices()
        val quota = failure(FailureKind.QUOTA_EXHAUSTED, "google")
        val shown = (0L until 6L).map { step -> notices.admit(quota, step * 4_000L) }
        assertEquals(listOf(true, false, false, false, false, false), shown)
    }

    @Test
    fun `a new cause, a quiet spell or successful speech shows it again`() {
        val notices = TtsFailureNotices()
        val offline = failure(FailureKind.OFFLINE, "edge-tts")
        assertTrue(notices.admit(offline, 0L))
        assertTrue(notices.admit(failure(FailureKind.TIMEOUT, "edge-tts"), 0L))
        assertTrue(notices.admit(offline, 0L))
        assertTrue(notices.admit(offline, TtsFailureNotices.REPEAT_GAP_MS))
        assertFalse(notices.admit(offline, TtsFailureNotices.REPEAT_GAP_MS))
        notices.played()
        assertTrue(notices.admit(offline, TtsFailureNotices.REPEAT_GAP_MS))
    }

    @Test
    fun `worker kind and provider name the cause`() {
        val edge = ProviderAudioEvent.Error("Edge TTS closed before completion.", FailureKind.PROVIDER_OUTAGE)
        val failure = ttsUserFailure(edge, MobileTtsMethod.EDGE_TTS)
        assertEquals(FailureKind.PROVIDER_OUTAGE, failure.kind)
        assertEquals("Microsoft Edge is having problems", failure.text("en").first)
    }

    @Test
    fun `thrown causes and key markers still classify`() {
        val offline = providerErrorEvent(UnknownHostException("Unable to resolve host"), "fallback")
        val failure = ttsUserFailure(offline, MobileTtsMethod.GOOGLE_TRANSLATE)
        assertEquals(FailureKind.OFFLINE, failure.kind)
        assertEquals("Can't reach Google Translate", failure.text("en").first)

        val missingKey = ttsUserFailure(ProviderAudioEvent.Error("NO_API_KEY:google"), MobileTtsMethod.GEMINI_LIVE)
        assertEquals(FailureKind.MISSING_KEY, missingKey.kind)
    }

    @Test
    fun `unknown causes name the feature`() {
        val other = ttsUserFailure(ProviderAudioEvent.Error("unexpected"), MobileTtsMethod.EDGE_TTS)
        val (title, hint) = other.text("en", UserFailureLocale.forLanguage("en").featureTextToSpeech)
        assertEquals("Text-to-speech failed", title)
        assertEquals("unexpected", hint)
        assertEquals("음성 읽기(TTS)", UserFailureLocale.forLanguage("ko").featureTextToSpeech)
        assertEquals("Đọc chữ (TTS)", UserFailureLocale.forLanguage("vi").featureTextToSpeech)
    }
}
