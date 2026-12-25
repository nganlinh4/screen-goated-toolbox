package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.service.preset.renderPresetMarkdownHtml
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** Replays the shared cases for what happens to an answer after its last word, which Windows replays too. */
class AnswerSharedCasesTest {
    @Test
    fun pagesOfASearchBecomeFootnotesInItsAnswer() = replay("search-sources.json") { case ->
        val event = case.getJSONObject("event")
        val answer = if (case.getString("provider") == "gemini") {
            parseGeminiCompletion(event)
        } else {
            consumeOpenAiCompletion("data: $event\n\n".reader().buffered(), {}, {})
        }
        assertEquals(case.getString("name"), case.getString("expected"), answer)
    }

    @Test
    fun footnotesAreLinksInTheResultWindow() = replay("search-sources.json") { case ->
        val answer = case.getString("expected")
        val html = renderPresetMarkdownHtml(answer)
        Regex("""(?m)^\[([^\]]+)]: (.+)$""").findAll(answer).forEach { match ->
            val label = match.groupValues[1]
            val address = match.groupValues[2]
            assertTrue("${case.getString("name")}: missing $address in $html", "href=\"$address\"" in html)
            assertFalse("${case.getString("name")}: unresolved [$label] in $html", "[$label]" in html)
            assertFalse("${case.getString("name")}: unresolved [$label ...] in $html", "[$label " in html)
            assertFalse("${case.getString("name")}: raw definition [$label]: in $html", "[$label]:" in html)
        }
    }

    @Test
    fun aPlaceOutsideTheAnswerIsIgnored() {
        val sources = SearchSources()
        sources.observe(
            JSONObject(
                """{"candidates":[{"groundingMetadata":{
                    "groundingChunks":[{"web":{"uri":"https://a.example","title":"a.example"}}],
                    "groundingSupports":[
                      {"segment":{"endIndex":2},"groundingChunkIndices":[0]},
                      {"segment":{"endIndex":900},"groundingChunkIndices":[0,7]}]}}]}""",
            ),
        )
        // Byte 2 is in the middle of the first letter.
        assertEquals("ế thì sao?\n\n---\n\n[¹ a.example][¹]\n\n[¹]: https://a.example", sources.apply("ế thì sao?"))
    }

    @Test
    fun aVoiceGetsTheWordsOfAnAnswer() = replay("spoken-text.json") { case ->
        assertEquals(case.getString("name"), case.getString("spoken"), spokenText(case.getString("markdown")))
    }

    private fun replay(fixture: String, check: (JSONObject) -> Unit) {
        val cases = JSONObject(File("../../parity-fixtures/preset-system/$fixture").readText()).getJSONArray("cases")
        for (index in 0 until cases.length()) check(cases.getJSONObject(index))
    }
}
