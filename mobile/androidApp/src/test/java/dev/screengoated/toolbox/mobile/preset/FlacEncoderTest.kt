package dev.screengoated.toolbox.mobile.preset

import java.io.File
import java.security.MessageDigest
import kotlin.math.abs
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class FlacEncoderTest {
    /** The sound described by the fixture; Windows builds the same one. */
    private fun voice(length: Int): ShortArray {
        var noise = 0x1234_5678
        return ShortArray(length) { at ->
            noise = noise xor (noise shl 13)
            noise = noise xor (noise ushr 17)
            noise = noise xor (noise shl 5)
            val tone = abs(at % 160 - 80) - 40
            val loudness = abs(at % 24_000 - 12_000) / 100
            (tone * loudness + (noise.toUInt() % 41u).toInt() - 20).toShort()
        }
    }

    @Test
    fun `both platforms write the same bytes`() {
        val fixture = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "parity-fixtures/preset-system/flac-encoding.json") }
            .first(File::isFile)
        val cases = JSONObject(fixture.readText()).getJSONArray("cases")
        repeat(cases.length()) { index ->
            val case = cases.getJSONObject(index)
            val flac = FlacEncoder.encode(voice(case.getInt("samples")), PresetAudioCodec.SAMPLE_RATE_HZ)
            assertEquals(case.getInt("bytes"), flac.size)
            val digest = MessageDigest.getInstance("SHA-256").digest(flac)
            assertEquals(case.getString("sha256"), digest.joinToString("") { "%02x".format(it) })
        }
    }

    @Test
    fun `a recording uploads in fewer bytes and anything else is sent as it is`() {
        val wav = PresetAudioCodec.encodePcm16MonoWav(voice(160_000))
        val upload = AudioUpload.fromWav(wav)
        assertEquals("audio.flac" to "audio/flac", upload.fileName to upload.mediaType)
        assertTrue(upload.bytes.size * 10 < wav.size * 7)

        val other = ByteArray(8193) { it.toByte() }
        for (bytes in listOf(other, PresetAudioCodec.encodePcm16MonoWav(ShortArray(0)))) {
            val unchanged = AudioUpload.fromWav(bytes)
            assertEquals("audio.wav" to "audio/wav", unchanged.fileName to unchanged.mediaType)
            assertSame(bytes, unchanged.bytes)
        }
    }
}
