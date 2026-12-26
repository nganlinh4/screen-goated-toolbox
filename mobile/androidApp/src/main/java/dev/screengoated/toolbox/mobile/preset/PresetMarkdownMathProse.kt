package dev.screengoated.toolbox.mobile.preset

import org.commonmark.ext.gfm.tables.TableCell
import org.commonmark.node.Block
import org.commonmark.node.Code
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.HtmlBlock
import org.commonmark.node.HtmlInline
import org.commonmark.node.IndentedCodeBlock
import org.commonmark.node.Node
import org.commonmark.node.Text

/**
 * Parser-context prose math operator replacement and raw HTML literal tag tracking.
 * Windows canonical source: `src/overlay/result/markdown_view/math_prose.rs`.
 */
internal fun updateHtmlLiteralDepth(html: String, currentDepth: Int): Int {
    var depth = currentDepth
    var i = 0
    val len = html.length
    while (i < len) {
        if (html[i] != '<') {
            i++
            continue
        }
        if (html.startsWith("<!--", i)) {
            val end = html.indexOf("-->", i + 4)
            if (end < 0) break
            i = end + 3
            continue
        }
        val tagEnd = html.indexOf('>', i + 1)
        if (tagEnd < 0) break
        val inner = html.substring(i + 1, tagEnd).trim()
        val closing = inner.startsWith("/")
        val rest = if (closing) inner.substring(1).trimStart() else inner
        val selfClosing = !closing && rest.endsWith("/")
        var nameEnd = 0
        while (nameEnd < rest.length && (rest[nameEnd].isAsciiAlnum() || rest[nameEnd] == '-')) {
            nameEnd++
        }
        val name = rest.substring(0, nameEnd)
        if (!selfClosing && isHtmlLiteralTag(name)) {
            depth = if (closing) maxOf(0, depth - 1) else depth + 1
        }
        i = tagEnd + 1
    }
    return depth
}

private fun isHtmlLiteralTag(name: String): Boolean =
    name.equals("code", ignoreCase = true) ||
        name.equals("pre", ignoreCase = true) ||
        name.equals("kbd", ignoreCase = true) ||
        name.equals("samp", ignoreCase = true) ||
        name.equals("script", ignoreCase = true) ||
        name.equals("style", ignoreCase = true)

internal fun applyProseMathSymbolsToAst(document: Node, mathPrefix: String) {
    fun walk(parent: Node, initialDepth: Int): Int {
        var depth = initialDepth
        var child = parent.firstChild
        while (child != null) {
            when (child) {
                is Code, is FencedCodeBlock, is IndentedCodeBlock, is HtmlBlock -> Unit
                is HtmlInline -> depth = updateHtmlLiteralDepth(child.literal, depth)
                is Text -> {
                    var next = child.next
                    if (next is Text) {
                        val merged = StringBuilder(child.literal)
                        while (next is Text) {
                            val after = next.next
                            merged.append(next.literal)
                            next.unlink()
                            next = after
                        }
                        child.literal = merged.toString()
                    }
                    if (depth == 0) {
                        child.literal = replaceProseMathSymbols(child.literal, mathPrefix)
                    }
                }
                is Block, is TableCell -> {
                    walk(child, 0)
                }
                else -> {
                    depth = walk(child, depth)
                }
            }
            child = child.next
        }
        return depth
    }
    walk(document, 0)
}

internal fun replaceProseMathSymbols(text: String, mathPrefix: String): String {
    if ('\\' !in text) return text
    var out: StringBuilder? = null
    var last = 0
    var i = 0
    val len = text.length
    while (i < len) {
        if (text[i] == '\\') {
            val match = proseOperatorBetweenOperands(text, i, mathPrefix)
            if (match != null) {
                val buf = out ?: StringBuilder(len).also { out = it }
                buf.append(text, last, i)
                buf.append(match.first)
                last = match.second
                i = match.second
                continue
            }
        }
        i++
    }
    val buf = out ?: return text
    buf.append(text, last, len)
    return buf.toString()
}

private fun proseOperatorBetweenOperands(
    text: String,
    bs: Int,
    mathPrefix: String,
): Pair<String, Int>? {
    if (bs == 0 || (text[bs - 1] != ' ' && text[bs - 1] != '\t')) return null
    val nameStart = bs + 1
    var nameEnd = nameStart
    while (nameEnd < text.length && text[nameEnd].isAsciiLetter()) nameEnd++
    if (nameEnd == nameStart) return null
    val next = text.getOrNull(nameEnd)
    if (next != ' ' && next != '\t') return null
    val sym = when (text.substring(nameStart, nameEnd)) {
        "times" -> "×"
        "div" -> "÷"
        "cdot" -> "·"
        "approx" -> "≈"
        "le", "leq" -> "≤"
        "ge", "geq" -> "≥"
        "ne", "neq" -> "≠"
        "pm" -> "±"
        "mp" -> "∓"
        else -> return null
    }
    val left = lastAsciiToken(text, bs) ?: return null
    val right = firstAsciiToken(text, nameEnd) ?: return null
    return if (isProseMathOperand(left, mathPrefix, isLeft = true) &&
        isProseMathOperand(right, mathPrefix, isLeft = false)
    ) {
        sym to nameEnd
    } else {
        null
    }
}

private fun lastAsciiToken(text: String, end: Int): String? {
    var j = end
    while (j > 0 && text[j - 1].isAsciiSpace()) j--
    if (j == 0) return null
    var i = j
    while (i > 0 && !text[i - 1].isAsciiSpace()) i--
    return text.substring(i, j)
}

private fun firstAsciiToken(text: String, start: Int): String? {
    var i = start
    while (i < text.length && text[i].isAsciiSpace()) i++
    if (i >= text.length) return null
    var j = i
    while (j < text.length && !text[j].isAsciiSpace()) j++
    return text.substring(i, j)
}

private fun isProseMathOperand(raw: String, mathPrefix: String, isLeft: Boolean): Boolean {
    if ('\\' in raw || ':' in raw) return false
    val token = if (isLeft) {
        raw.trimStart('(', '[', '"', '\'')
    } else {
        raw.trimEnd('.', ',', ';', ':', ')', ']', '!', '?', '"', '\'')
    }
    if (token.isEmpty()) return false
    if (mathPrefix.isNotEmpty()) {
        val parsed = parsePlaceholderTokenAt(token, 0, mathPrefix)
        if (parsed != null && parsed.second == token.length) return true
    }
    if (isLeft && (token.endsWith(')') || token.endsWith(']'))) return true
    if (!isLeft && (token.startsWith('(') || token.startsWith('['))) return true
    val core = token
        .trimStart('+', '-', '−', '$', '€', '£', '¥', '₩', '₫')
        .trimEnd('%', '$', '€', '£', '¥', '₩', '₫')
    if (core.isEmpty()) return false
    if (core.any { it in '0'..'9' }) {
        var idx = 0
        while (idx < core.length) {
            val cp = core.codePointAt(idx)
            val ok = cp in '0'.code..'9'.code ||
                (cp <= 127 && cp.toChar() in ".,/+-") ||
                cp == '−'.code ||
                isAsciiLetterCodePoint(cp) ||
                isUnicodeMathLetterCodePoint(cp)
            if (!ok) return false
            idx += Character.charCount(cp)
        }
        return true
    }
    val cp = core.codePointAt(0)
    return Character.charCount(cp) == core.length &&
        (isAsciiLetterCodePoint(cp) || isUnicodeMathLetterCodePoint(cp))
}
