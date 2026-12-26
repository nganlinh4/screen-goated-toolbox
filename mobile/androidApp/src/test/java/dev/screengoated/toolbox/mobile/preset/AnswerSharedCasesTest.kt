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

    @Test
    fun latexMathMatchesSharedCases() = replay("markdown-math.json") { case ->
        val name = case.getString("name")
        val markdown = case.getString("markdown")
        val protected = protectMarkdownMath(markdown)
        val expectedSpans = case.getJSONArray("spans").let { array ->
            (0 until array.length()).map { idx ->
                val item = array.getJSONObject(idx)
                item.getBoolean("display") to item.getString("tex")
            }
        }
        val actualSpans = protected.spans.map { it.display to it.tex }
        assertEquals(name, expectedSpans, actualSpans)

        val html = renderPresetMarkdownHtml(markdown)
        assertFalse("$name: leaked token", protected.prefix in html)
        protected.spans.forEach { span ->
            assertTrue("$name: empty raw source", span.raw.isNotEmpty())
            val expectedHtml = mathPlaceholderHtml(span)
            assertTrue("$name: missing $expectedHtml in $html", expectedHtml in html)
        }
        if (expectedSpans.isEmpty()) {
            assertFalse("$name: unexpected math in $html", "sgt-math" in html)
        }
        case.optJSONArray("must_contain_html")?.let { required ->
            for (idx in 0 until required.length()) {
                val needle = required.getString(idx)
                assertTrue("$name: missing expected html $needle in $html", needle in html)
            }
        }
        case.optJSONArray("must_contain_text")?.let { required ->
            val plain = html.replace(Regex("<[^>]+>"), "")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&amp;", "&")
            for (idx in 0 until required.length()) {
                val needle = required.getString(idx)
                assertTrue("$name: missing expected text $needle in $plain", needle in plain)
            }
        }
        case.optJSONArray("must_not_contain_html")?.let { forbidden ->
            for (idx in 0 until forbidden.length()) {
                val bad = forbidden.getString(idx)
                assertFalse("$name: unsafe html $bad in $html", bad in html)
            }
        }
        if (case.has("expected_body_rows")) {
            val expectedRows = case.getInt("expected_body_rows")
            val tbody = html.substringAfter("<tbody>", "").substringBefore("</tbody>", "")
            val actualRows = Regex("<tr>").findAll(tbody).count()
            assertEquals("$name: expected $expectedRows tbody rows in $html", expectedRows, actualRows)
        }
        case.optJSONArray("expected_order")?.let { ordered ->
            var cursor = 0
            for (idx in 0 until ordered.length()) {
                val needle = ordered.getString(idx)
                val found = html.indexOf(needle, startIndex = cursor)
                assertTrue("$name: missing ordered fragment $needle after $cursor in $html", found >= 0)
                cursor = found + needle.length
            }
        }
    }

    @Test
    fun listNestedIndentedCodeRestoresRawDelimitedSource() {
        val html = renderPresetMarkdownHtml("- Step:\n\n        echo \$x\$")
        assertTrue("got $html", "echo \$x\$" in html)
        assertFalse("got $html", "sgt-math" in html)
        assertFalse("got $html", "SGTMATH" in html)
    }

    private fun replay(fixture: String, check: (JSONObject) -> Unit) {
        val cases = JSONObject(File("../../parity-fixtures/preset-system/$fixture").readText()).getJSONArray("cases")
        for (index in 0 until cases.length()) check(cases.getJSONObject(index))
    }
}
