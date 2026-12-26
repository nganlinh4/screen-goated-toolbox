package dev.screengoated.toolbox.mobile.preset

/**
 * Content validation rules for `$...$`, `$$...$$`, `\[...\]`, and `\(...\)`.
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
            val s = analyzeTex(tex)
            if (!isValidInlineDollarSummary(tex, s)) return null
            val postfixRate = !s.hasCommand &&
                !s.hasStrongMath &&
                markdown[pos - 1] in '0'..'9' &&
                next == '/' &&
                pos + 2 < len &&
                Character.isLetter(markdown.codePointAt(pos + 2))
            if (postfixRate) return null
            return pos to (pos + 1)
        }
        pos++
    }
    return null
}

internal fun isUnicodeMathLetterCodePoint(cp: Int): Boolean =
    cp in 0x0370..0x03FF || cp in 0x2100..0x214F || cp in 0x1D400..0x1D7FF

private enum class PrevToken { NONE, SINGLE_LETTER, WORD, NUMBER, CLOSE_DELIM, OTHER }

private data class TexSummary(
    val validStructure: Boolean,
    val hasNonAsciiProse: Boolean,
    val hasAsciiArrow: Boolean,
    val hasStrongMath: Boolean,
    val hasCommand: Boolean,
    val hasAnyMathOp: Boolean,
    val hasFuncCall: Boolean,
    val hasLongBareWord: Boolean,
    val hasTwoLetterBareWord: Boolean,
    val hasSnakeIdent: Boolean,
    val hasAdjacentWordPair: Boolean,
    val hasProsePunct: Boolean,
    val hasTopLevelCommaSpace: Boolean,
    val startsWithDigit: Boolean,
    val endsWithDigit: Boolean,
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
    var bracketDepth = 0
    var parenDepth = 0
    var parenEverNegative = false
    var combinedDepth = 0
    var combinedEverNegative = false
    var hasIntervalSep = false
    var hasNonAsciiProse = false
    var hasAsciiArrow = false
    var hasStrongMath = false
    var hasCommand = false
    var hasAnyMathOp = false
    var hasFuncCall = false
    var hasLongBareWord = false
    var hasTwoLetterBareWord = false
    var hasSnakeIdent = false
    var hasAdjacentWordPair = false
    var hasProsePunct = false
    var hasTopLevelCommaSpace = false
    val trimmed = tex.trim()
    val startsWithDigit = trimmed.firstOrNull()?.let { it in '0'..'9' } == true
    val endsWithDigit = trimmed.lastOrNull()?.let { it in '0'..'9' } == true
    var hasAlnumOrCommand = false
    var prevToken = PrevToken.NONE
    var seenSpace = false
    var valid = true

    while (i < len) {
        val cp = tex.codePointAt(i)
        val cpLen = Character.charCount(cp)
        if (cp <= 127 && cp.toChar().isAsciiSpace()) {
            seenSpace = true
            i++
            continue
        }
        if (cp == '\\'.code) {
            hasStrongMath = true
            hasAnyMathOp = true
            prevToken = PrevToken.OTHER
            seenSpace = false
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

        if (isAsciiLetterCodePoint(cp)) {
            val wordStart = i
            while (i < len && tex[i].isAsciiLetter()) i++
            val wordLen = i - wordStart
            hasAlnumOrCommand = true
            val nextChar = tex.getOrNull(i)
            if (nextChar == '(') {
                hasFuncCall = true
                prevToken = PrevToken.OTHER
            } else if (wordLen >= 2) {
                if (seenSpace && (prevToken == PrevToken.WORD || prevToken == PrevToken.NUMBER || prevToken == PrevToken.SINGLE_LETTER)) {
                    hasAdjacentWordPair = true
                }
                if (wordLen >= 3) hasLongBareWord = true else hasTwoLetterBareWord = true
                prevToken = PrevToken.WORD
            } else {
                prevToken = PrevToken.SINGLE_LETTER
            }
            seenSpace = false
            continue
        }

        if (cp in '0'.code..'9'.code) {
            while (i < len && tex[i] in '0'..'9') i++
            hasAlnumOrCommand = true
            if (seenSpace && prevToken == PrevToken.WORD) hasAdjacentWordPair = true
            prevToken = PrevToken.NUMBER
            seenSpace = false
            continue
        }

        if (cp > 127 && Character.isLetter(cp)) {
            hasAlnumOrCommand = true
            if (isUnicodeMathLetterCodePoint(cp)) {
                prevToken = PrevToken.SINGLE_LETTER
            } else {
                hasNonAsciiProse = true
                prevToken = PrevToken.WORD
            }
            seenSpace = false
            i += cpLen
            continue
        }

        if (Character.isLetterOrDigit(cp)) hasAlnumOrCommand = true

        val isRightArrow = cp == '-'.code && tex.getOrNull(i + 1) == '>'
        val isLeftArrow = cp == '<'.code &&
            tex.getOrNull(i + 1) == '-' &&
            tex.getOrNull(i + 2).let { it == null || it.isAsciiSpace() }
        if (isRightArrow || isLeftArrow) {
            hasAsciiArrow = true
            prevToken = PrevToken.OTHER
            seenSpace = false
            i += 2
            continue
        }

        if (cp == '!'.code) {
            if (!seenSpace &&
                (prevToken == PrevToken.SINGLE_LETTER || prevToken == PrevToken.NUMBER || prevToken == PrevToken.CLOSE_DELIM)
            ) {
                hasAnyMathOp = true
                prevToken = PrevToken.CLOSE_DELIM
            } else {
                hasProsePunct = true
                prevToken = PrevToken.OTHER
            }
            seenSpace = false
            i++
            continue
        }

        if (cp == '_'.code) {
            val next = tex.getOrNull(i + 1)
            val bracedSub = next == '{'
            val multiAfter = next != null && next.isAsciiLetter() && tex.getOrNull(i + 2)?.isAsciiLetter() == true
            val wordBefore = !seenSpace && prevToken == PrevToken.WORD
            if (bracedSub || (!wordBefore && !multiAfter)) {
                hasStrongMath = true
                hasAnyMathOp = true
            } else {
                hasSnakeIdent = true
            }
            prevToken = PrevToken.OTHER
            seenSpace = false
            i++
            continue
        }

        if (cp <= 127 && cp.toChar() in "^=<>{}*") {
            hasStrongMath = true
            hasAnyMathOp = true
        } else if (cp.toChar() in "+-/~≠≤≥×÷±≈∑∫√∞") {
            hasAnyMathOp = true
        } else if (cp <= 127 && cp.toChar() in "\"?:") {
            hasProsePunct = true
        }
        if (cp == ','.code || cp == ';'.code) {
            hasIntervalSep = true
            if (cp == ','.code &&
                braceDepth == 0 &&
                parenDepth == 0 &&
                bracketDepth == 0 &&
                tex.getOrNull(i + 1)?.isAsciiSpace() == true
            ) {
                hasTopLevelCommaSpace = true
            }
        }

        var closedDelim = false
        when (cp) {
            '{'.code -> braceDepth++
            '}'.code -> {
                if (braceDepth == 0) {
                    valid = false
                    break
                }
                braceDepth--
                closedDelim = true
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
                closedDelim = true
            }
            '['.code -> {
                bracketOpen++
                bracketDepth++
                combinedDepth++
            }
            ']'.code -> {
                bracketClose++
                bracketDepth = maxOf(0, bracketDepth - 1)
                if (combinedDepth == 0) combinedEverNegative = true else combinedDepth--
                closedDelim = true
            }
        }
        prevToken = if (closedDelim) PrevToken.CLOSE_DELIM else PrevToken.OTHER
        seenSpace = false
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
        hasNonAsciiProse = hasNonAsciiProse,
        hasAsciiArrow = hasAsciiArrow,
        hasStrongMath = hasStrongMath,
        hasCommand = hasCommand,
        hasAnyMathOp = hasAnyMathOp,
        hasFuncCall = hasFuncCall,
        hasLongBareWord = hasLongBareWord,
        hasTwoLetterBareWord = hasTwoLetterBareWord,
        hasSnakeIdent = hasSnakeIdent,
        hasAdjacentWordPair = hasAdjacentWordPair,
        hasProsePunct = hasProsePunct,
        hasTopLevelCommaSpace = hasTopLevelCommaSpace,
        startsWithDigit = startsWithDigit,
        endsWithDigit = endsWithDigit,
        hasAlnumOrCommand = hasAlnumOrCommand,
    )
}

private fun isSingleVarOrMonomial(tex: String): Boolean {
    var rest = tex.trim()
    if (rest.isNotEmpty() && (rest[0] == '+' || rest[0] == '-' || rest[0] == '−')) {
        rest = rest.substring(1).trimStart()
    }
    if (rest.isNotEmpty() && rest[0] in '0'..'9') {
        var pos = 0
        while (pos < rest.length && (rest[pos] in '0'..'9' || rest[pos] == '.' || rest[pos] == ',')) {
            pos++
        }
        rest = rest.substring(pos).trimStart()
    }
    if (rest.isEmpty()) return false
    val cp = rest.codePointAt(0)
    return Character.charCount(cp) == rest.length &&
        (isAsciiLetterCodePoint(cp) || isUnicodeMathLetterCodePoint(cp))
}

private fun isValidInlineDollarSummary(tex: String, s: TexSummary): Boolean {
    if (tex.isEmpty() || "**" in tex) return false
    if (!s.validStructure || !s.hasAlnumOrCommand || s.hasNonAsciiProse || s.hasAsciiArrow) return false
    if (s.hasCommand || s.hasStrongMath) return true
    if (s.hasLongBareWord || s.hasSnakeIdent || s.hasAdjacentWordPair || s.hasProsePunct) return false
    if (s.hasTopLevelCommaSpace && (s.hasTwoLetterBareWord || (s.startsWithDigit && s.endsWithDigit))) {
        return false
    }
    return true
}

internal fun isValidInlineDollarTex(tex: String): Boolean {
    if (tex.isEmpty() || "**" in tex) return false
    return isValidInlineDollarSummary(tex, analyzeTex(tex))
}

internal fun isValidDisplayMathTex(tex: String): Boolean {
    if (tex.isEmpty()) return false
    val s = analyzeTex(tex)
    if (!s.validStructure || !s.hasAlnumOrCommand || s.hasNonAsciiProse || s.hasAsciiArrow) return false
    if (s.hasCommand || s.hasStrongMath) return true
    return !(s.hasLongBareWord || s.hasSnakeIdent || s.hasAdjacentWordPair || s.hasProsePunct)
}

internal fun isValidBackslashMathTex(tex: String): Boolean {
    if (tex.isEmpty() || "**" in tex) return false
    val s = analyzeTex(tex)
    if (!s.validStructure || !s.hasAlnumOrCommand || s.hasNonAsciiProse || s.hasAsciiArrow) return false
    if (s.hasCommand || s.hasStrongMath) return true
    if (s.hasProsePunct || s.hasLongBareWord || s.hasSnakeIdent || s.hasAdjacentWordPair) return false
    return s.hasAnyMathOp || s.hasFuncCall || isSingleVarOrMonomial(tex)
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

internal fun isAsciiLetterCodePoint(cp: Int): Boolean =
    (cp in 'a'.code..'z'.code) || (cp in 'A'.code..'Z'.code)
