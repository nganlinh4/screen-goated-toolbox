package dev.screengoated.toolbox.mobile.parity

import dev.screengoated.toolbox.mobile.service.tts.splitGoogleTtsText
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import java.nio.file.Files
import java.nio.file.Paths

/**
 * Replays parity-fixtures/tts-runtime/google-split.json, generated from the
 * Windows `split_google_tts_text` (src/api/tts/worker/worker_google.rs).
 * See .claude/parity/tts-runtime.md.
 */
class GoogleTtsTextSplitterParityTest {
    @Test
    fun splitMatchesGoldenFixture() {
        val candidates = listOf(
            Paths.get("..", "parity-fixtures", "tts-runtime", "google-split.json"),
            Paths.get("..", "..", "parity-fixtures", "tts-runtime", "google-split.json"),
            Paths.get("parity-fixtures", "tts-runtime", "google-split.json"),
        )
        val path = candidates.firstOrNull { Files.exists(it) }
            ?: error("Missing tts-runtime google-split fixture. Tried: $candidates")
        val doc = Json.parseToJsonElement(Files.readAllBytes(path).decodeToString()).jsonObject
        val maxChars = doc["maxChars"]!!.jsonPrimitive.int
        for (caseElement in doc["cases"]!!.jsonArray) {
            val case = caseElement.jsonObject
            val text = case["parts"]!!.jsonArray.joinToString("") { part ->
                val pair = part.jsonArray
                pair[0].jsonPrimitive.content.repeat(pair[1].jsonPrimitive.int)
            }
            val expected = case["expect"]!!.jsonArray.map { it.jsonPrimitive.content }
            assertEquals(case["name"]!!.jsonPrimitive.content, expected, splitGoogleTtsText(text, maxChars))
        }
    }
}
