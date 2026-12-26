package dev.screengoated.toolbox.mobile.preset

/**
 * Content validation rules for `$...$`, `$$...$$`, `\[...\]`, `\(...\)`, and
 * the prose safety net for stray LaTeX math symbol commands.
 * Windows canonical source: `src/overlay/result/markdown_view/math_validate.rs`.
 */
internal fun findInlineDollarClose(
    markdown: String,
    openPos: Int,
    lineIsTable: Boolean,
): Pair<Int, Int>? {
    if (openPos > 0 && markdown[openPos - 1].isAsciiAlnum()) return null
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

private data class TexSummary(
    val validStructure: Boolean,
    val hasNonAsciiOutsideText: Boolean,
    val hasAsciiArrow: Boolean,
    val hasSpace: Boolean,
    val hasStrongMath: Boolean,
    val hasCommand: Boolean,
    val hasAnyMathOp: Boolean,
    val hasFuncCall: Boolean,
    val hasBareMultiLetterWord: Boolean,
    val hasAlnumOrCommand: Boolean,
)

private fun isTextGroupMacro(cmd: String): Boolean = when (cmd) {
    "text", "textrm", "textbf", "textit", "textsf", "texttt", "textnormal",
    "mathrm", "mathbf", "mathit", "mathsf", "mathtt", "operatorname", "mbox", "hbox",
    -> true
    else -> false
}

private fun analyzeTex(tex: String): TexSummary {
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
    var hasNonAsciiOutsideText = false
    var hasAsciiArrow = false
    var hasSpace = false
    var hasStrongMath = false
    var hasCommand = false
    var hasAnyMathOp = false
    var hasFuncCall = false
    var hasBareMultiLetterWord = false
    var hasAlnumOrCommand = false
    var asciiWordRun = 0
    var valid = true

    while (i < len) {
        val cp = tex.codePointAt(i)
        val cpLen = Character.charCount(cp)
        if (cp == '\\'.code) {
            hasStrongMath = true
            hasAnyMathOp = true
            asciiWordRun = 0
            if (i + 1 >= len) break
            val nextCp = tex.codePointAt(i + 1)
            val nextLen = Character.charCount(nextCp)
            if (!isAsciiLetterCodePoint(nextCp)) {
                i += 1 + nextLen
                continue
            }
            hasCommand = true
            hasAlnumOrCommand = true
            val nameStart = i + 1
            var nameEnd = nameStart
            while (nameEnd < len && tex[nameEnd].isAsciiLetter()) nameEnd++
            val cmd = tex.substring(nameStart, nameEnd)
            i = nameEnd

            if (isTextGroupMacro(cmd)) {
                val after = skipBracedGroup(tex, i)
                if (after == null) {
                    valid = false
                    break
                }
                i = after
                continue
            }
            if (cmd == "left") {
                val after = skipLrDelimiter(tex, i)
                if (after == null) {
                    valid = false
                    break
                }
                lrDepth++
                i = after
                continue
            }
            if (cmd == "right") {
                val after = skipLrDelimiter(tex, i)
                if (after == null || lrDepth == 0) {
                    valid = false
                    break
                }
                lrDepth--
                i = after
                continue
            }
            continue
        }

        if (cp > 127 && Character.isLetter(cp)) hasNonAsciiOutsideText = true
        if (Character.isLetterOrDigit(cp)) hasAlnumOrCommand = true
        if (isAsciiLetterCodePoint(cp)) {
            asciiWordRun++
            val nextChar = tex.getOrNull(i + 1)
            if (nextChar == null || !nextChar.isAsciiLetter()) {
                if (asciiWordRun >= 2 && nextChar != '(') {
                    hasBareMultiLetterWord = true
                } else if (asciiWordRun == 1 && nextChar == '(') {
                    hasFuncCall = true
                }
            }
        } else {
            asciiWordRun = 0
        }

        if (cp <= 127 && cp.toChar().isAsciiSpace()) hasSpace = true
        if ((cp == '-'.code && tex.getOrNull(i + 1) == '>') ||
            (cp == '<'.code && tex.getOrNull(i + 1) == '-')
        ) {
            hasAsciiArrow = true
            i += 2
            continue
        }
        if (cp <= 127 && cp.toChar() in "^_=<>{}*") {
            hasStrongMath = true
            hasAnyMathOp = true
        } else if (cp.toChar() in "+-/~≠≤≥×÷±≈∑∫√∞") {
            hasAnyMathOp = true
        }
        if (cp == ','.code || cp == ';'.code) hasIntervalSep = true

        when (cp) {
            '{'.code -> braceDepth++
            '}'.code -> {
                if (braceDepth == 0) {
                    valid = false
                    break
                }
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

    val standardOrHalfOpen = !combinedEverNegative &&
        parenOpen + bracketOpen == parenClose + bracketClose &&
        (parenOpen == parenClose || hasIntervalSep)
    val frenchOpenInterval = !parenEverNegative &&
        parenOpen == parenClose &&
        bracketOpen == bracketClose &&
        bracketOpen > 0 &&
        hasIntervalSep
    val validStructure =
        valid && braceDepth == 0 && lrDepth == 0 && (standardOrHalfOpen || frenchOpenInterval)

    return TexSummary(
        validStructure = validStructure,
        hasNonAsciiOutsideText = hasNonAsciiOutsideText,
        hasAsciiArrow = hasAsciiArrow,
        hasSpace = hasSpace,
        hasStrongMath = hasStrongMath,
        hasCommand = hasCommand,
        hasAnyMathOp = hasAnyMathOp,
        hasFuncCall = hasFuncCall,
        hasBareMultiLetterWord = hasBareMultiLetterWord,
        hasAlnumOrCommand = hasAlnumOrCommand,
    )
}

internal fun isValidInlineDollarTex(tex: String): Boolean {
    if (tex.isEmpty() || "**" in tex) return false
    val s = analyzeTex(tex)
    if (!s.validStructure || s.hasNonAsciiOutsideText || s.hasAsciiArrow) return false
    if (s.hasSpace && !s.hasStrongMath && s.hasBareMultiLetterWord) return false
    return true
}

internal fun isValidDisplayMathTex(tex: String): Boolean {
    if (tex.isEmpty()) return false
    val s = analyzeTex(tex)
    return s.validStructure && s.hasAlnumOrCommand && !s.hasNonAsciiOutsideText
}

internal fun isValidBackslashMathTex(tex: String): Boolean {
    if (tex.isEmpty() || "**" in tex) return false
    val s = analyzeTex(tex)
    if (!s.validStructure || s.hasNonAsciiOutsideText || s.hasAsciiArrow) return false
    if (s.hasCommand || s.hasStrongMath) return true
    return !s.hasBareMultiLetterWord && (s.hasAnyMathOp || s.hasFuncCall)
}

internal fun proseMathSymbol(markdown: String, backslashPos: Int): Pair<String, Int>? {
    if (backslashPos > 0) {
        val prev = markdown[backslashPos - 1]
        if (prev.isAsciiAlnum() || prev == '_' || prev == ':' || prev == '\\' || prev == '/') {
            return null
        }
    }
    val nameStart = backslashPos + 1
    var nameEnd = nameStart
    while (nameEnd < markdown.length && markdown[nameEnd].isAsciiLetter()) nameEnd++
    if (nameEnd == nameStart) return null
    val next = markdown.getOrNull(nameEnd)
    if (next != null && (next.isAsciiAlnum() || next == '_' || next == '\\' || next == '/')) {
        return null
    }
    val sym = when (markdown.substring(nameStart, nameEnd)) {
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
    return sym to nameEnd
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

private fun isAsciiLetterCodePoint(cp: Int): Boolean =
    (cp in 'a'.code..'z'.code) || (cp in 'A'.code..'Z'.code)
