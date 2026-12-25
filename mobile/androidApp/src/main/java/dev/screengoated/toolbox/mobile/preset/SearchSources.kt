package dev.screengoated.toolbox.mobile.preset

import org.json.JSONArray
import org.json.JSONObject

/** More would bury the answer. */
private const val PAGES_PER_PLACE = 2
private const val PAGES_WITHOUT_PLACE = 8

/** `[1.4, 1.7]` and `【7†L8-L10】`, with the space before them. */
private val MARKS = Regex(""" *(?:\[\s*\d{1,3}\.\d{1,3}\s*(?:,\s*\d{1,3}\.\d{1,3}\s*)*\]|【\d*†[^】]*】)""")

/**
 * The pages that a web search used arrive next to its answer, not in it. This puts
 * footnotes in place of the marks that models leave there, which mean nothing to a
 * reader. The addresses stand at the end, once each: they can be very long, and the
 * text gets copied. Windows: `src/api/search_sources.rs`.
 */
internal class SearchSources {
    private data class Page(val site: String, val url: String) {
        val isUsable get() = url.startsWith("http") && site.isNotEmpty()
    }

    /** Up to this byte of the answer, these pages support it. */
    private data class Support(val end: Int, val pages: List<Int>)

    private var searched = false
    private var pages = listOf<Page>()
    private var supports = listOf<Support>()

    /** Notes the sources in a provider event, or in a whole response. */
    fun observe(event: JSONObject) {
        event.optJSONArray("candidates")?.optJSONObject(0)
            ?.optJSONObject("groundingMetadata")?.let(::observeGemini)
        val choice = event.optJSONArray("choices")?.optJSONObject(0) ?: return
        for (part in listOf("delta", "message")) {
            choice.optJSONObject(part)?.optJSONArray("executed_tools")?.objects()?.forEach(::observeGroq)
        }
    }

    private fun observeGemini(metadata: JSONObject) {
        val chunks = metadata.optJSONArray("groundingChunks") ?: return
        searched = true
        pages = chunks.objects().map { chunk ->
            val web = chunk.optJSONObject("web")
            Page(site = web?.optString("title").orEmpty(), url = web?.optString("uri").orEmpty())
        }
        supports = metadata.optJSONArray("groundingSupports")?.objects().orEmpty().mapNotNull { support ->
            val end = support.optJSONObject("segment")?.optInt("endIndex", -1) ?: -1
            val indices = support.optJSONArray("groundingChunkIndices") ?: return@mapNotNull null
            if (end < 0) return@mapNotNull null
            Support(
                end = end,
                pages = (0 until indices.length()).map { indices.optInt(it, -1) }
                    .filter { pages.getOrNull(it)?.isUsable == true }
                    .take(PAGES_PER_PLACE),
            )
        }.sortedBy(Support::end)
    }

    /**
     * Groq's marks count pages in a way that its events do not explain, so only
     * the pages that the model opened are named.
     */
    private fun observeGroq(tool: JSONObject) {
        searched = true
        if (tool.optString("type") != "browser.open") return
        val page = openedPage(tool.optString("output")) ?: return
        if (page !in pages) pages = pages + page
    }

    /**
     * The browser shows a page as numbered lines, the address first:
     * `L1: URL: https://…`, with a long address on the line after.
     */
    private fun openedPage(output: String): Page? {
        if ("URL:" !in output) return null
        val url = output.substringAfter("URL:").trimStart().split(Regex("\\s+"), limit = 3).take(2)
            .firstOrNull { it.startsWith("http") } ?: return null
        val host = url.substringAfter("://", "").substringBefore('/').ifEmpty { return null }
        return Page(site = host.removePrefix("www."), url = url)
    }

    fun apply(answer: String): String {
        if (!searched) return answer
        val bytes = answer.toByteArray()
        val numbered = mutableListOf<Int>()
        val cited = StringBuilder()
        var done = 0
        for (support in supports) {
            if (support.end < done || !bytes.isCharacterEnd(support.end)) continue
            cited.append(String(bytes, done, support.end - done).replace(MARKS, ""))
            done = support.end
            for (page in support.pages) {
                if (page !in numbered) numbered += page
                cited.append(" [${footnote(numbered.indexOf(page) + 1)}]")
            }
            // Directly after a footnote, these would make it another kind of link.
            if (support.pages.isNotEmpty() && done < bytes.size && bytes[done].toInt().toChar() in "([:") {
                cited.append(' ')
            }
        }
        cited.append(String(bytes, done, bytes.size - done).replace(MARKS, ""))

        if (numbered.isEmpty()) {
            numbered += pages.indices.filter { pages[it].isUsable }.take(PAGES_WITHOUT_PLACE)
        }
        if (numbered.isEmpty()) return cited.toString()
        val names = numbered.mapIndexed { index, page ->
            footnote(index + 1).let { "[$it ${pages[page].site}][$it]" }
        }
        val addresses = numbered.mapIndexed { index, page -> "[${footnote(index + 1)}]: ${pages[page].url}" }
        val text = withoutWholeFence(cited.toString()) ?: cited
        return listOf(text.trimEnd(), "---", names.joinToString(" · "), addresses.joinToString("\n"))
            .joinToString("\n\n")
    }
}

private fun footnote(number: Int): String =
    number.toString().map { "⁰¹²³⁴⁵⁶⁷⁸⁹"[it.digitToInt()] }.joinToString("")

private fun JSONArray.objects(): List<JSONObject> = (0 until length()).mapNotNull(::optJSONObject)

/** Whether a character of this UTF-8 text ends before the byte at [index]. */
private fun ByteArray.isCharacterEnd(index: Int): Boolean =
    index == size || (index in indices && this[index].toInt() and 0xC0 != 0x80)
