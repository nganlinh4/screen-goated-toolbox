package dev.screengoated.toolbox.mobile.preset

/**
 * Markdown syntax skippers and inline `$...$` validation rules for `PresetMarkdownMath.kt`.
 * Windows canonical source: `src/overlay/result/markdown_view/math_rules.rs`.
 */
internal fun startsListItem(content: String): Boolean {
    if (content.length >= 2 &&
        (content[0] == '-' || content[0] == '*' || content[0] == '+') &&
        (content[1] == ' ' || content[1] == '\t')
    ) {
        return true
    }
    var digits = 0
    while (digits < content.length && content[digits] in '0'..'9') digits++
    return digits in 1..9 &&
        digits + 1 < content.length &&
        (content[digits] == '.' || content[digits] == ')') &&
        (content[digits + 1] == ' ' || content[digits + 1] == '\t')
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

internal fun findUnescapedSeq(
    text: String,
    start: Int,
    delim: String,
    allowBlankLines: Boolean,
): Pair<Int, Int>? {
    var pos = start
    while (pos + delim.length <= text.length) {
        if (!allowBlankLines && hasBlankLine(text, pos)) return null
        if (text.startsWith(delim, pos) && !isEscaped(text, pos)) {
            return pos to (pos + delim.length)
        }
        pos++
    }
    return null
}

internal fun findDisplayBracketClose(text: String, start: Int): Pair<Int, Int>? {
    val len = text.length
    var pos = start
    while (pos + 2 <= len) {
        if (text[pos] == '\\' && text[pos + 1] == ']' && !isEscaped(text, pos)) {
            var tail = pos + 2
            while (tail < len && (text[tail] == ' ' || text[tail] == '\t')) tail++
            if (tail == len || text[tail] == '\n' || text[tail] == '\r') {
                return pos to (pos + 2)
            }
        }
        pos++
    }
    return null
}

internal fun findInlineDollarClose(
    markdown: String,
    openPos: Int,
    lineIsTable: Boolean,
): Pair<Int, Int>? {
    if (openPos > 0 && Character.isLetterOrDigit(markdown.codePointBefore(openPos))) return null
    val len = markdown.length
    val start = openPos + 1
    if (start >= len || markdown[start].isAsciiSpace()) return null

    var pos = start
    while (pos < len) {
        val ch = markdown[pos]
        if (ch == '\n' || ch == '\r') return null
        if (ch == '*' && pos + 1 < len && markdown[pos + 1] == '*') return null
        if (lineIsTable && ch == '|') return null
        if (ch == '\\') {
            val nextLen = if (pos + 1 < len) Character.charCount(markdown.codePointAt(pos + 1)) else 0
            pos += 1 + nextLen
            continue
        }
        if (ch == '$') {
            val next = markdown.getOrNull(pos + 1)
            val nextAsciiAlnum = next != null && next.isAsciiAlnum()
            if (pos == start || markdown[pos - 1].isAsciiSpace() || next == '$' || nextAsciiAlnum) {
                return null
            }
            val tex = markdown.substring(start, pos)
            return if (isValidInlineDollarTex(tex)) pos to (pos + 1) else null
        }
        pos++
    }
    return null
}

private fun isValidInlineDollarTex(tex: String): Boolean {
    val len = tex.length
    var i = 0
    var braceDepth = 0
    var lrDepth = 0
    var parenOpen = 0
    var parenClose = 0
    var bracketOpen = 0
    var bracketClose = 0
    var parenDepth = 0
    var parenEverNegative = false
    var combinedDepth = 0
    var combinedEverNegative = false
    var hasIntervalSep = false
    var hasSpace = false
    var hasStrongMath = false
    var hasMultiLetterWord = false
    var asciiWordRun = 0

    while (i < len) {
        val cp = tex.codePointAt(i)
        val cpLen = Character.charCount(cp)
        if (cp == '\\'.code) {
            hasStrongMath = true
            asciiWordRun = 0
            if (i + 1 >= len) break
            val nextCp = tex.codePointAt(i + 1)
            val nextLen = Character.charCount(nextCp)
            if (!isAsciiLetterCodePoint(nextCp)) {
                i += 1 + nextLen
                continue
            }
            val nameStart = i + 1
            var nameEnd = nameStart
            while (nameEnd < len && tex[nameEnd].isAsciiLetter()) nameEnd++
            val cmd = tex.substring(nameStart, nameEnd)
            i = nameEnd

            when (cmd) {
                "text", "textrm", "textbf", "textit", "textsf", "texttt", "textnormal" -> {
                    i = skipBracedGroup(tex, i) ?: return false
                    continue
                }
                "left" -> {
                    i = skipLrDelimiter(tex, i) ?: return false
                    lrDepth++
                    continue
                }
                "right" -> {
                    i = skipLrDelimiter(tex, i) ?: return false
                    if (lrDepth == 0) return false
                    lrDepth--
                    continue
                }
            }
            continue
        }

        if (cp > 127 && Character.isLetter(cp)) return false
        if (isAsciiLetterCodePoint(cp)) {
            asciiWordRun++
            if (asciiWordRun >= 2) hasMultiLetterWord = true
        } else {
            asciiWordRun = 0
        }
        if (cp <= 127 && cp.toChar().isAsciiSpace()) hasSpace = true
        if (cp <= 127 && cp.toChar() in "^_=<>{}+*") hasStrongMath = true
        if (cp == ','.code || cp == ';'.code) hasIntervalSep = true

        when (cp) {
            '{'.code -> braceDepth++
            '}'.code -> {
                if (braceDepth == 0) return false
                braceDepth--
            }
            '('.code -> {
                parenOpen++
                parenDepth++
                combinedDepth++
            }
            ')'.code -> {
                parenClose++
                if (parenDepth == 0) parenEverNegative = true else parenDepth--
                if (combinedDepth == 0) combinedEverNegative = true else combinedDepth--
            }
            '['.code -> {
                bracketOpen++
                combinedDepth++
            }
            ']'.code -> {
                bracketClose++
                if (combinedDepth == 0) combinedEverNegative = true else combinedDepth--
            }
        }
        i += cpLen
    }

    if (braceDepth != 0 || lrDepth != 0) return false
    val standardOrHalfOpen = !combinedEverNegative &&
        parenOpen + bracketOpen == parenClose + bracketClose &&
        (parenOpen == parenClose || hasIntervalSep)
    val frenchOpenInterval = !parenEverNegative &&
        parenOpen == parenClose &&
        bracketOpen == bracketClose &&
        bracketOpen > 0 &&
        hasIntervalSep
    if (!standardOrHalfOpen && !frenchOpenInterval) return false
    if (hasSpace && !hasStrongMath && hasMultiLetterWord) return false
    return true
}

private fun skipBracedGroup(input: String, start: Int): Int? {
    var pos = start
    while (pos < input.length && input[pos].isAsciiSpace()) pos++
    if (pos >= input.length || input[pos] != '{') return null
    var depth = 0
    while (pos < input.length) {
        if (input[pos] == '\\') {
            val nextLen = if (pos + 1 < input.length) Character.charCount(input.codePointAt(pos + 1)) else 0
            pos += 1 + nextLen
            continue
        }
        if (input[pos] == '{') {
            depth++
        } else if (input[pos] == '}') {
            depth--
            if (depth == 0) return pos + 1
        }
        pos++
    }
    return null
}

private fun skipLrDelimiter(input: String, start: Int): Int? {
    var pos = start
    while (pos < input.length && input[pos].isAsciiSpace()) pos++
    if (pos >= input.length) return null
    if (input[pos] == '\\') {
        pos++
        if (pos >= input.length) return null
        val cp = input.codePointAt(pos)
        if (isAsciiLetterCodePoint(cp)) {
            while (pos < input.length && input[pos].isAsciiLetter()) pos++
            return pos
        }
        return pos + Character.charCount(cp)
    }
    return pos + Character.charCount(input.codePointAt(pos))
}

internal fun Char.isAsciiSpace(): Boolean =
    this == ' ' || this == '\t' || this == '\n' || this == '\r' || this == '\u000C'

private fun Char.isHtmlSpace(): Boolean =
    this == ' ' || this == '\t' || this == '\r' || this == '\n'

internal fun Char.isAsciiLetter(): Boolean = this in 'a'..'z' || this in 'A'..'Z'

private fun Char.isAsciiAlnum(): Boolean = isAsciiLetter() || this in '0'..'9'

private fun isAsciiLetterCodePoint(cp: Int): Boolean =
    (cp in 'a'.code..'z'.code) || (cp in 'A'.code..'Z'.code)
