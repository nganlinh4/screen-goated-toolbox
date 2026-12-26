package dev.screengoated.toolbox.mobile.preset

/**
 * Markdown block/inline skippers and delimiter search helpers for `PresetMarkdownMath.kt`.
 * Windows canonical source: `src/overlay/result/markdown_view/math_markdown.rs`.
 */
internal fun visualIndent(line: String): Int {
    var col = 0
    for (ch in line) {
        when (ch) {
            ' ' -> col++
            '\t' -> col += 4 - (col % 4)
            else -> break
        }
    }
    return col
}

internal fun stripQuotePrefix(line: String): Pair<Int, String> =
    stripUpToQuotePrefixes(line, Int.MAX_VALUE)

internal fun stripUpToQuotePrefixes(line: String, maxDepth: Int): Pair<Int, String> {
    var rest = line
    var depth = 0
    while (depth < maxDepth) {
        var spaces = 0
        while (spaces < rest.length && spaces < 3 && rest[spaces] == ' ') spaces++
        if (spaces < rest.length && rest[spaces] == '>') {
            depth++
            val after = spaces + 1
            rest = if (after < rest.length && rest[after] == ' ') {
                rest.substring(after + 1)
            } else {
                rest.substring(after)
            }
        } else {
            break
        }
    }
    return depth to rest
}

internal fun parseFenceOpener(content: String): Pair<Char, Int>? {
    if (content.isEmpty()) return null
    val marker = content[0]
    if (marker != '`' && marker != '~') return null
    var run = 0
    while (run < content.length && content[run] == marker) run++
    return if (run >= 3 && (marker == '~' || '`' !in content.substring(run))) {
        marker to run
    } else {
        null
    }
}

internal fun isFenceCloser(content: String, marker: Char, count: Int): Boolean {
    var run = 0
    while (run < content.length && content[run] == marker) run++
    return run >= count && content.substring(run).isBlank()
}

internal fun listItemContentIndent(line: String, markerIndent: Int): Pair<Int, String>? {
    val content = line.trimStart(' ', '\t')
    val markerLen = if (content.isNotEmpty() && (content[0] == '-' || content[0] == '*' || content[0] == '+')) {
        1
    } else {
        var digits = 0
        while (digits < content.length && content[digits] in '0'..'9') digits++
        if (digits in 1..9 && digits < content.length && (content[digits] == '.' || content[digits] == ')')) {
            digits + 1
        } else {
            return null
        }
    }
    val rest = content.substring(markerLen)
    if (rest.isEmpty()) return (markerIndent + markerLen + 1) to ""
    if (rest[0] != ' ' && rest[0] != '\t') return null
    var col = markerIndent + markerLen
    val startCol = col
    for (ch in rest) {
        when (ch) {
            ' ' -> col++
            '\t' -> col += 4 - (col % 4)
            else -> break
        }
    }
    val after = rest.trimStart(' ', '\t')
    val gap = col - startCol
    val indent = if (after.isEmpty() || gap > 4) startCol + 1 else col
    return indent to after
}

internal fun atBlockPrefix(prefix: String): Boolean {
    var rest = prefix
    while (true) {
        rest = rest.trimStart(' ', '\t')
        if (rest.isEmpty()) return true
        if (rest[0] == '>') {
            rest = rest.substring(1)
            continue
        }
        if (rest.length >= 2 &&
            (rest[0] == '-' || rest[0] == '*' || rest[0] == '+') &&
            (rest[1] == ' ' || rest[1] == '\t')
        ) {
            rest = rest.substring(2)
            continue
        }
        var digits = 0
        while (digits < rest.length && rest[digits] in '0'..'9') digits++
        if (digits in 1..9 &&
            digits + 1 < rest.length &&
            (rest[digits] == '.' || rest[digits] == ')') &&
            (rest[digits + 1] == ' ' || rest[digits + 1] == '\t')
        ) {
            rest = rest.substring(digits + 2)
            continue
        }
        return false
    }
}

internal fun isTableSeparatorLine(line: String): Boolean {
    val trimmed = line.trim()
    if (trimmed.isEmpty() || '|' !in trimmed || '-' !in trimmed) return false
    return trimmed.all { it == '|' || it == '-' || it == ':' || it == ' ' || it == '\t' }
}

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

private fun isEscaped(text: String, pos: Int): Boolean {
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

internal fun findMultilineDisplayClose(
    markdown: String,
    bodyStart: Int,
    delim: String,
    openQuoteDepth: Int,
    openListBase: Int,
): Pair<Int, String>? {
    val len = markdown.length
    val firstNl = markdown.indexOf('\n', bodyStart)
    if (firstNl < 0) return null
    val firstLineRest = markdown.substring(bodyStart, firstNl).trimEnd('\r')
    if (delim == "\\]" && containsUnescapedSeq(firstLineRest, "\\[")) return null

    val texLines = mutableListOf(firstLineRest)
    var pos = firstNl + 1
    while (pos < len) {
        val nl = markdown.indexOf('\n', pos)
        val lineEnd = if (nl < 0) len else nl + 1
        val rawLine = markdown.substring(pos, lineEnd).trimEnd('\r', '\n')

        val (strippedQd, inner) = stripUpToQuotePrefixes(rawLine, openQuoteDepth)
        if (strippedQd < openQuoteDepth) return null
        val innerOffset = pos + (rawLine.length - inner.length)
        val (extraQd, fullInner) = stripQuotePrefix(inner)
        val lineQd = strippedQd + extraQd
        val vis = visualIndent(inner)
        val content = inner.trimStart(' ', '\t')

        if (content.isNotEmpty() && vis < openListBase) return null
        if (vis <= openListBase + 3 && parseFenceOpener(content) != null) return null

        val nextLineIsSep = lineEnd < len && run {
            val nextNl = markdown.indexOf('\n', lineEnd)
            val nextEnd = if (nextNl < 0) len else nextNl + 1
            val nextLine = markdown.substring(lineEnd, nextEnd).trimEnd('\r', '\n')
            val (nextQd, nextFull) = stripQuotePrefix(nextLine)
            nextQd == lineQd && isTableSeparatorLine(nextFull)
        }
        if (isTableSeparatorLine(fullInner) || nextLineIsSep) return null

        if (delim == "$$") {
            var cursor = 0
            while (cursor + 2 <= inner.length) {
                if (inner[cursor] == '$') {
                    var run = 0
                    while (cursor + run < inner.length && inner[cursor + run] == '$') run++
                    if (run == 2 && !isEscaped(inner, cursor)) {
                        var tail = cursor + 2
                        while (tail < inner.length && (inner[tail] == ' ' || inner[tail] == '\t')) tail++
                        if (tail == inner.length) {
                            texLines.add(inner.substring(0, cursor))
                            return (innerOffset + cursor + 2) to texLines.joinToString("\n").trim()
                        }
                        return null
                    }
                    cursor += run
                    continue
                }
                cursor++
            }
        } else if (delim == "\\]") {
            var cursor = 0
            while (cursor + 2 <= inner.length) {
                if (inner[cursor] == '\\' && !isEscaped(inner, cursor)) {
                    if (inner[cursor + 1] == '[') return null
                    if (inner[cursor + 1] == ']') {
                        texLines.add(inner.substring(0, cursor))
                        return (innerOffset + cursor + 2) to texLines.joinToString("\n").trim()
                    }
                }
                cursor++
            }
        }

        texLines.add(inner)
        pos = lineEnd
    }
    return null
}

private fun containsUnescapedSeq(text: String, delim: String): Boolean {
    var pos = 0
    while (pos + delim.length <= text.length) {
        if (text.startsWith(delim, pos) && !isEscaped(text, pos)) return true
        pos++
    }
    return false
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
