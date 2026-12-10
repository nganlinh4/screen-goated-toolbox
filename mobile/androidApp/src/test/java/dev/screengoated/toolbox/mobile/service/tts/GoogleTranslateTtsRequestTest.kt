package dev.screengoated.toolbox.mobile.service.tts

import dev.screengoated.toolbox.mobile.model.MobileEdgeTtsSettings
import dev.screengoated.toolbox.mobile.model.MobileTtsMethod
import dev.screengoated.toolbox.mobile.model.MobileTtsSpeedPreset
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The translate_tts request matches Windows `handle_google_tts` (src/api/tts/worker/worker_google.rs). */
class GoogleTranslateTtsRequestTest {
    /**
     * Replays parity-fixtures/tts-runtime/google-speed.json. Android has no
     * request profiles (TTS Playground, narration), so every request follows
     * its settings snapshot and only the cases without a profile apply.
     */
    @Test
    fun speedMatchesTheSharedFixture() {
        val cases = ttsRuntimeFixture("google-speed.json").getValue("cases").jsonArray.map { it.jsonObject }
        val withoutProfile = cases.filter { it.getValue("profileSpeed") is JsonNull }
        assertTrue(withoutProfile.isNotEmpty())
        for (case in withoutProfile) {
            val speed = MobileTtsSpeedPreset.valueOf(case.getValue("globalSpeed").jsonPrimitive.content.uppercase())
            val realtime = case.getValue("realtime").jsonPrimitive.boolean
            // A non-realtime request asks the same whichever of its modes queues it.
            val modes = if (realtime) {
                listOf(TtsRequestMode.REALTIME)
            } else {
                TtsRequestMode.entries - TtsRequestMode.REALTIME
            }
            for (mode in modes) {
                assertEquals(
                    "${case.getValue("name").jsonPrimitive.content} ($mode)",
                    case.getValue("expect").jsonPrimitive.content,
                    googleTtsSpeed(request(speed, mode)),
                )
            }
        }
    }

    @Test
    fun urlCarriesTheWindowsParameters() {
        val url = googleTtsUrl("Hello, world & more", "en", "0.75").toHttpUrl()
        assertEquals("/translate_tts", url.encodedPath)
        assertEquals(listOf("ie", "q", "tl", "ttsspeed", "client"), url.queryParameterNames.toList())
        assertEquals("UTF-8", url.queryParameter("ie"))
        assertEquals("Hello, world & more", url.queryParameter("q"))
        assertEquals("en", url.queryParameter("tl"))
        assertEquals("0.75", url.queryParameter("ttsspeed"))
        assertEquals("tw-ob", url.queryParameter("client"))
    }

    private fun request(speed: MobileTtsSpeedPreset, mode: TtsRequestMode) = TtsRequest(
        text = "hello",
        consumer = TtsConsumer.RESULT_OVERLAY,
        priority = TtsPriority.USER,
        requestMode = mode,
        settingsSnapshot = TtsRequestSettingsSnapshot(
            method = MobileTtsMethod.GOOGLE_TRANSLATE,
            geminiModel = "test-live-model",
            geminiVoice = "Aoede",
            speedPreset = speed,
            languageConditions = emptyList(),
            edgeSettings = MobileEdgeTtsSettings(),
        ),
        ownerToken = "test",
    )
}
