package dev.screengoated.toolbox.mobile.preset

/**
 * Inline Markdown skippers and same-line delimiter search helpers for `PresetMarkdownMath.kt`.
 * Windows canonical source: `src/overlay/result/markdown_view/math_markdown.rs`.
 */
internal fun isLinkReferenceDefinition(content: String): Boolean {
    if (content.isEmpty() || content[0] != '[') return false
    var i = 1
    var hasLabelChar = false
    while (i < content.length) {
        val ch = content[i]
        if (ch == '\\') {
            hasLabelChar = true
            i += 2
            continue
        }
        if (ch == '[') return false
        if (ch == ']') {
            return hasLabelChar && i + 1 < content.length && content[i + 1] == ':'
        }
        if (!ch.isAsciiSpace()) hasLabelChar = true
        i++
    }
    return false
}

internal fun findLinkDestClose(text: String, start: Int): Int? {
    val len = text.length
    var pos = start
    var parenDepth = 1
    var inAngle = false
    var quote = '\u0000'

    while (pos < len) {
        if (hasBlankLine(text, pos)) return null
        val ch = text[pos]
        if (ch == '\\') {
            pos += 2
            continue
        }
        if (quote != '\u0000') {
            if (ch == quote) quote = '\u0000'
            pos++
            continue
        }
        if (inAngle) {
            if (ch == '\n' || ch == '<') return null
            if (ch == '>') inAngle = false
            pos++
            continue
        }
        when {
            ch == '<' && (pos == start || text[pos - 1].isAsciiSpace()) -> inAngle = true
            ch == '"' || ch == '\'' -> quote = ch
            ch == '(' -> parenDepth++
            ch == ')' -> {
                parenDepth--
                if (parenDepth == 0) return pos + 1
            }
        }
        pos++
    }
    return null
}

internal fun findHtmlOrAutolinkEnd(markdown: String, start: Int): Int? {
    val len = markdown.length
    if (markdown.startsWith("<!--", start)) {
        val close = markdown.indexOf("-->", start + 4)
        return if (close >= 0) close + 3 else null
    }
    if (start + 1 >= len) return null
    val second = markdown[start + 1]

    if (second.isAsciiLetter()) {
        var pos = start + 1
        var hasColonOrAt = false
        while (pos < len) {
            val ch = markdown[pos]
            if (ch == '>') {
                if (hasColonOrAt && pos > start + 2) return pos + 1
                break
            }
            if (ch.isAsciiSpace() || ch == '<') break
            if ((ch == ':' && pos >= start + 3) || ch == '@') hasColonOrAt = true
            pos++
        }
    }

    if (second == '/') {
        var pos = start + 2
        if (pos >= len || !markdown[pos].isAsciiLetter()) return null
        while (pos < len && (markdown[pos].isAsciiAlnum() || markdown[pos] == '-')) pos++
        while (pos < len && markdown[pos].isHtmlSpace()) {
            if (hasBlankLine(markdown, pos)) return null
            pos++
        }
        return if (pos < len && markdown[pos] == '>') pos + 1 else null
    }

    if (!second.isAsciiLetter()) return null
    var pos = start + 2
    while (pos < len && (markdown[pos].isAsciiAlnum() || markdown[pos] == '-')) pos++
    while (true) {
        val wsStart = pos
        while (pos < len && markdown[pos].isHtmlSpace()) {
            if (hasBlankLine(markdown, pos)) return null
            pos++
        }
        if (pos >= len) return null
        if (markdown[pos] == '>') return pos + 1
        if (markdown[pos] == '/' && pos + 1 < len && markdown[pos + 1] == '>') return pos + 2
        if (pos == wsStart) return null
        val firstAttr = markdown[pos]
        if (!(firstAttr.isAsciiLetter() || firstAttr == '_' || firstAttr == ':')) return null
        pos++
        while (pos < len && (markdown[pos].isAsciiAlnum() || markdown[pos] in "_.:-")) pos++
        val afterName = pos
        while (pos < len && markdown[pos].isHtmlSpace()) {
            if (hasBlankLine(markdown, pos)) return null
            pos++
        }
        if (pos >= len || markdown[pos] != '=') {
            pos = afterName
            continue
        }
        pos++
        while (pos < len && markdown[pos].isHtmlSpace()) {
            if (hasBlankLine(markdown, pos)) return null
            pos++
        }
        if (pos >= len) return null
        val q = markdown[pos]
        if (q == '"' || q == '\'') {
            pos++
            while (pos < len && markdown[pos] != q) {
                if (hasBlankLine(markdown, pos)) return null
                pos++
            }
            if (pos >= len) return null
            pos++
        } else {
            val valStart = pos
            while (pos < len && !markdown[pos].isAsciiSpace() && markdown[pos] !in "\"'=<>`") {
                pos++
            }
            if (pos == valStart) return null
        }
    }
}

internal fun findClosingTicks(text: String, start: Int, ticks: Int): Int? {
    var pos = start
    while (pos < text.length) {
        if (text[pos] == '`') {
            var run = 0
            while (pos + run < text.length && text[pos + run] == '`') run++
            if (run == ticks) return pos + run
            pos += run
        } else {
            pos++
        }
    }
    return null
}

internal fun isEscaped(text: String, pos: Int): Boolean {
    var backslashes = 0
    var cursor = pos
    while (cursor > 0 && text[cursor - 1] == '\\') {
        backslashes++
        cursor--
    }
    return backslashes % 2 == 1
}

internal fun hasBlankLine(text: String, pos: Int): Boolean {
    if (pos >= text.length || text[pos] != '\n') return false
    var next = pos + 1
    while (next < text.length && text[next] == '\r') next++
    return next < text.length && text[next] == '\n'
}

internal fun findSameLineSeq(
    text: String,
    start: Int,
    delim: String,
    lineIsTable: Boolean,
): Pair<Int, Int>? {
    var pos = start
    while (pos + delim.length <= text.length) {
        val ch = text[pos]
        if (ch == '\n' || ch == '\r') return null
        if (lineIsTable && ch == '|' && !isEscaped(text, pos)) return null
        if (delim == "$$" && ch == '$') {
            var run = 0
            while (pos + run < text.length && text[pos + run] == '$') run++
            if (run == 2 && !isEscaped(text, pos)) return pos to (pos + 2)
            pos += run
            continue
        }
        if (text.startsWith(delim, pos) && !isEscaped(text, pos)) {
            return pos to (pos + delim.length)
        }
        pos++
    }
    return null
}

internal fun Char.isAsciiSpace(): Boolean =
    this == ' ' || this == '\t' || this == '\n' || this == '\r' || this == '\u000C'

private fun Char.isHtmlSpace(): Boolean =
    this == ' ' || this == '\t' || this == '\r' || this == '\n'

internal fun Char.isAsciiLetter(): Boolean = this in 'a'..'z' || this in 'A'..'Z'

internal fun Char.isAsciiAlnum(): Boolean = isAsciiLetter() || this in '0'..'9'
