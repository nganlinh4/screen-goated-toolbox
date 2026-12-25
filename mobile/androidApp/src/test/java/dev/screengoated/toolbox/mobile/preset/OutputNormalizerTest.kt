package dev.screengoated.toolbox.mobile.preset

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File

class OutputNormalizerTest {
    @Test
    fun removesOnlyInitialLineBreaksAcrossStreamChunks() {
        val painted = shown(listOf("\r", "\n\n", "  result", "\nnext"))
        assertEquals("  result\nnext", painted)
        assertEquals(painted, OutputNormalizer().finish("\r\n  result\nnext"))
    }

    @Test
    fun fenceAroundTheWholeAnswerIsTakenOffLikeOnWindows() {
        val fixture = JSONObject(File("../../parity-fixtures/preset-system/text-provider-routing.json").readText())
        val cases = fixture.getJSONObject("output_normalization").getJSONArray("whole_answer_fences")
        for (index in 0 until cases.length()) {
            val case = cases.getJSONObject(index)
            val parts = case.getJSONArray("chunks")
            val chunks = (0 until parts.length())
                .map { parts.getString(it).replace("<restart>", TextApiClient.WIPE_SIGNAL) }
            assertEquals(case.getString("name"), case.getString("shown"), shown(chunks))
            val received = chunks.joinToString("").substringAfterLast(TextApiClient.WIPE_SIGNAL)
            assertEquals(case.getString("name"), case.getString("final"), OutputNormalizer().finish(received))
        }
    }

    private fun shown(chunks: List<String>): String {
        val normalizer = OutputNormalizer()
        var painted = ""
        for (text in chunks.mapNotNull(normalizer::observe)) {
            painted = if (text.startsWith(TextApiClient.WIPE_SIGNAL)) {
                text.removePrefix(TextApiClient.WIPE_SIGNAL)
            } else {
                painted + text
            }
        }
        return painted
    }
}
