package dev.screengoated.toolbox.mobile.preset

import java.io.File
import okio.Buffer
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AudioUploadStorageTest {
    @Test
    fun uploadKeepsTheEntirePayloadAndOptionalLanguageField() {
        val fixture = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "parity-fixtures/preset-system/audio-runtime.json") }
            .first(File::isFile)
        val expected = JSONObject(fixture.readText()).getJSONObject("attachment_storage")
        assertEquals(false, expected.getBoolean("temporary_upload_copy"))
        assertEquals("delete_on_close", expected.getString("capture_spool"))
        val recording = ShortArray(8193) { (it % 256).toShort() }
        val upload = AudioUpload.fromWav(PresetAudioCodec.encodePcm16MonoWav(recording))
        for (language in listOf(null, "en")) {
            val request = transcriptionMultipart("selected", upload, language)
            assertEquals(if (language == null) 2 else 3, request.size)
            val field = request.part(1)
            assertTrue(requireNotNull(field.headers)["Content-Disposition"].orEmpty()
                .endsWith("filename=\"${expected.getString("multipart_name")}\""))
            assertEquals(expected.getString("media_type"), field.body.contentType().toString())
            repeat(2) {
                val buffer = Buffer()
                field.body.writeTo(buffer)
                assertArrayEquals(upload.bytes, buffer.readByteArray())
            }
            if (language != null) {
                val buffer = Buffer()
                request.part(2).body.writeTo(buffer)
                assertEquals(language, buffer.readUtf8())
            }
        }
    }
}
