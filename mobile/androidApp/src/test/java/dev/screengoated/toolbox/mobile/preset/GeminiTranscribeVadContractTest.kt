package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.live.GeminiTranscribeVad
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GeminiTranscribeVadContractTest {
    @Test
    fun `shared speech boundary constants and connection reset match Windows`() {
        val fixture = sequenceOf(File(".."), File("../.."), File("."))
            .map { File(it, "parity-fixtures/gemini-transcribe-lifecycle/contract.json") }
            .first { it.isFile }
        val contract = Json.parseToJsonElement(fixture.readText()).jsonObject.getValue("hybridVad").jsonObject
        assertEquals(contract.getValue("speechRms").jsonPrimitive.double, GeminiTranscribeVad.SPEECH_RMS, 0.0)
        assertEquals(contract.getValue("trailingAudioMs").jsonPrimitive.long, GeminiTranscribeVad.TRAILING_AUDIO_MS)
        assertEquals(contract.getValue("endSilenceMs").jsonPrimitive.long, GeminiTranscribeVad.END_SILENCE_MS)
        val vad = GeminiTranscribeVad()
        assertFalse(vad.observeRms(0.1, 0))
        assertFalse(vad.isSafeGap())
        vad.reset()
        assertTrue(vad.isSafeGap())
        assertFalse(vad.pollEnd(1000))
        assertFalse(vad.observeRms(0.1, 1000))
        assertTrue(vad.pollEnd(1420))
        assertFalse(vad.pollEnd(2000))
    }
}
