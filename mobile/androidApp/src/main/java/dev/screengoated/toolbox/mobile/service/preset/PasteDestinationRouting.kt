package dev.screengoated.toolbox.mobile.service.preset

import java.text.BreakIterator
import java.util.Locale

/** Source boundaries never grant authority to mutate an abandoned destination. */
internal class PasteDestinationRouting {
    private var previous = ""
    private var cut = 0
    fun detach() { cut = previous.length }
    fun project(text: String): Pair<String, Int> {
        val mapped = mappedCut(previous, text, cut)
        return text.substring(mapped) to mapped
    }
    fun accept(event: ProvisionalPasteEvent, boundary: Int, replaceable: Boolean) {
        when (event) {
            is ProvisionalPasteEvent.Interim -> if (replaceable) { previous = event.text; cut = boundary }
            else -> { previous = ""; cut = 0 }
        }
    }

    /**
     * Follows the boundary to the last surviving word or symbol before it, so
     * rewording earlier speech while the tail grows never replays delivered text.
     */
    private fun mappedCut(old: String, new: String, boundary: Int): Int {
        if (boundary == 0) return 0
        val left = words(old)
        val right = words(new)
        val pairs = alignedWords(left, right)
        fun blank(token: String) = token.all(Char::isWhitespace)
        var anchor = pairs.indexOfLast { (l, _) -> left[l].end <= boundary && !blank(left[l].text) }
        if (anchor < 0) return 0
        while (anchor + 1 < pairs.size) {
            val (l, r) = pairs[anchor + 1]
            val consecutive = l == pairs[anchor].first + 1 && r == pairs[anchor].second + 1
            if (!consecutive || left[l].end > boundary || !blank(left[l].text)) break
            anchor += 1
        }
        return right[pairs[anchor].second].end
    }

    /** Shared prefix and suffix plus a longest common subsequence of the changed middle. */
    private fun alignedWords(left: List<Token>, right: List<Token>): List<Pair<Int, Int>> {
        fun same(l: Int, r: Int) = left[l].text == right[r].text
        val shorter = minOf(left.size, right.size)
        val prefix = (0 until shorter).takeWhile { same(it, it) }.size
        val suffix = (0 until shorter - prefix)
            .takeWhile { same(left.size - 1 - it, right.size - 1 - it) }.size
        val n = left.size - prefix - suffix
        val m = right.size - prefix - suffix
        val pairs = (0 until prefix).map { it to it }.toMutableList()
        if (n.toLong() * m <= MAX_ALIGNMENT_CELLS) {
            val lcs = IntArray((n + 1) * (m + 1))
            for (i in n - 1 downTo 0) for (j in m - 1 downTo 0) {
                lcs[i * (m + 1) + j] = if (same(prefix + i, prefix + j)) lcs[(i + 1) * (m + 1) + j + 1] + 1
                    else maxOf(lcs[(i + 1) * (m + 1) + j], lcs[i * (m + 1) + j + 1])
            }
            var i = 0
            var j = 0
            while (i < n && j < m) {
                when {
                    same(prefix + i, prefix + j) -> { pairs += (prefix + i) to (prefix + j); i++; j++ }
                    lcs[(i + 1) * (m + 1) + j] >= lcs[i * (m + 1) + j + 1] -> i++
                    else -> j++
                }
            }
        }
        (0 until suffix).forEach { pairs += (prefix + n + it) to (prefix + m + it) }
        return pairs
    }

    private class Token(val text: String, val end: Int)

    private fun words(text: String): List<Token> {
        val iterator = BreakIterator.getWordInstance(Locale.ROOT)
        iterator.setText(text)
        var start = iterator.first()
        return buildList {
            var end = iterator.next()
            while (end != BreakIterator.DONE) {
                add(Token(text.substring(start, end), end))
                start = end
                end = iterator.next()
            }
        }
    }

    private companion object {
        const val MAX_ALIGNMENT_CELLS = 1_000_000L
    }
}
