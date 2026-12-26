package dev.screengoated.toolbox.mobile.preset

/**
 * LaTeX math detection for Markdown result rendering and spoken text.
 * Windows canonical source: `src/overlay/result/markdown_view/math.rs`.
 */
internal data class MarkdownMathSpan(
    val display: Boolean,
    val tex: String,
)

internal data class ProtectedMarkdownMath(
    val text: String,
    val spans: List<MarkdownMathSpan>,
    val prefix: String,
) {
    val isEmpty: Boolean get() = spans.isEmpty()
}

internal fun mathPlaceholderHtml(span: MarkdownMathSpan): String {
    val cssClass = if (span.display) "sgt-math sgt-math-display" else "sgt-math sgt-math-inline"
    return """<span class="$cssClass">${escapeHtmlText(span.tex)}</span>"""
}

internal fun protectMarkdownMath(markdown: String): ProtectedMarkdownMath {
    var prefix = "SGTMATH"
    while (prefix in markdown) {
        prefix += "X"
    }

    val len = markdown.length
    val out = StringBuilder(len)
    val spans = mutableListOf<MarkdownMathSpan>()
    var i = 0
    var atLineStart = true
    var fenceMarker = '\u0000'
    var fenceLen = 0

    fun pushSpan(display: Boolean, tex: String) {
        val idx = spans.size
        spans.add(MarkdownMathSpan(display = display, tex = tex))
        out.append(prefix).append(idx).append('E')
    }

    while (i < len) {
        if (atLineStart) {
            val nl = markdown.indexOf('\n', i)
            val lineEnd = if (nl < 0) len else nl + 1
            val line = markdown.substring(i, lineEnd).trimEnd('\r', '\n')
            var indent = 0
            while (indent < line.length && line[indent] == ' ') indent++
            val content = line.substring(indent)

            if (fenceLen > 0) {
                var run = 0
                while (run < content.length && content[run] == fenceMarker) run++
                if (indent <= 3 && run >= fenceLen && content.substring(run).isBlank()) {
                    fenceLen = 0
                    fenceMarker = '\u0000'
                }
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }
            if (indent <= 3 && content.isNotEmpty() && (content[0] == '`' || content[0] == '~')) {
                val marker = content[0]
                var run = 0
                while (run < content.length && content[run] == marker) run++
                if (run >= 3 && (marker == '~' || '`' !in content.substring(run))) {
                    fenceMarker = marker
                    fenceLen = run
                    out.append(markdown, i, lineEnd)
                    i = lineEnd
                    continue
                }
            }
            atLineStart = false
        }

        val ch = markdown[i]
        if (ch == '\n') {
            out.append('\n')
            i++
            atLineStart = true
            continue
        }

        if (ch == '`') {
            var run = 0
            while (i + run < len && markdown[i + run] == '`') run++
            val close = findClosingTicks(markdown, i + run, run)
            if (close != null) {
                out.append(markdown, i, close)
                atLineStart = close > i && markdown[close - 1] == '\n'
                i = close
            } else {
                out.append(markdown, i, i + run)
                i += run
            }
            continue
        }

        if (ch == '\\' && i + 1 < len) {
            if (markdown[i + 1] == '[') {
                val found = findUnescapedSeq(markdown, i + 2, "\\]", allowBlankLines = true)
                if (found != null) {
                    val tex = markdown.substring(i + 2, found.first).trim()
                    if (tex.isNotEmpty()) {
                        pushSpan(display = true, tex = tex)
                        i = found.second
                        continue
                    }
                }
            }
            if (markdown[i + 1] == '(') {
                val found = findUnescapedSeq(markdown, i + 2, "\\)", allowBlankLines = false)
                if (found != null) {
                    val tex = markdown.substring(i + 2, found.first).trim()
                    if (tex.isNotEmpty()) {
                        pushSpan(display = false, tex = tex)
                        i = found.second
                        continue
                    }
                }
            }
            val next = markdown[i + 1]
            out.append(ch).append(next)
            atLineStart = next == '\n'
            i += 2
            continue
        }

        if (ch == '$') {
            var run = 0
            while (i + run < len && markdown[i + run] == '$') run++
            if (run == 2) {
                val found = findUnescapedSeq(markdown, i + 2, "$$", allowBlankLines = true)
                if (found != null) {
                    val tex = markdown.substring(i + 2, found.first).trim()
                    if (tex.isNotEmpty()) {
                        pushSpan(display = true, tex = tex)
                        i = found.second
                        continue
                    }
                }
                out.append("$$")
                i += 2
                continue
            }
            if (run > 2) {
                out.append(markdown, i, i + run)
                i += run
                continue
            }
            val found = findInlineDollarClose(markdown, i + 1)
            if (found != null) {
                val tex = markdown.substring(i + 1, found.first)
                if (tex.isNotEmpty()) {
                    pushSpan(display = false, tex = tex)
                    i = found.second
                    continue
                }
            }
            out.append('$')
            i++
            continue
        }

        out.append(ch)
        i++
    }

    return ProtectedMarkdownMath(text = out.toString(), spans = spans, prefix = prefix)
}

internal fun restoreMathPlaceholdersInHtml(html: String, protected: ProtectedMarkdownMath): String {
    if (protected.isEmpty || protected.prefix !in html) return html
    val out = StringBuilder(html.length + protected.spans.size * 48)
    var i = 0
    var inCodeBlock = false
    while (i < html.length) {
        if (html.startsWith("<pre><code", i)) {
            inCodeBlock = true
        } else if (inCodeBlock && html.startsWith("</code></pre>", i)) {
            inCodeBlock = false
        }
        if (html.startsWith(protected.prefix, i)) {
            val parsed = parsePlaceholderAt(html, i, protected.prefix)
            if (parsed != null) {
                val span = protected.spans.getOrNull(parsed.first)
                if (span != null) {
                    out.append(if (inCodeBlock) escapeHtmlText(span.tex) else mathPlaceholderHtml(span))
                    i += parsed.second
                    continue
                }
            }
        }
        out.append(html[i])
        i++
    }
    return out.toString()
}

internal fun expandSpokenMathPlaceholders(text: String, protected: ProtectedMarkdownMath): String {
    if (protected.isEmpty || protected.prefix !in text) return text
    val out = StringBuilder(text.length)
    var i = 0
    while (i < text.length) {
        val pos = text.indexOf(protected.prefix, i)
        if (pos < 0) {
            out.append(text, i, text.length)
            break
        }
        out.append(text, i, pos)
        val parsed = parsePlaceholderAt(text, pos, protected.prefix)
        val span = parsed?.let { protected.spans.getOrNull(it.first) }
        if (parsed != null && span != null) {
            out.append(spokenMath(span.tex))
            i = pos + parsed.second
        } else {
            out.append(protected.prefix)
            i = pos + protected.prefix.length
        }
    }
    return out.toString()
}

internal fun spokenMath(tex: String): String {
    val out = StringBuilder(tex.length)
    renderSpokenSlice(tex, out)
    return out.toString().trim().replace(Regex("""\s+"""), " ")
}

private fun parsePlaceholderAt(text: String, start: Int, prefix: String): Pair<Int, Int>? {
    if (!text.startsWith(prefix, start)) return null
    var pos = start + prefix.length
    val digitStart = pos
    while (pos < text.length && text[pos] in '0'..'9') pos++
    if (pos == digitStart || pos >= text.length || text[pos] != 'E') return null
    val index = text.substring(digitStart, pos).toIntOrNull() ?: return null
    return index to (pos + 1 - start)
}

private fun findClosingTicks(text: String, start: Int, ticks: Int): Int? {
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

private fun hasBlankLine(text: String, pos: Int): Boolean {
    if (pos >= text.length || text[pos] != '\n') return false
    var next = pos + 1
    while (next < text.length && text[next] == '\r') next++
    return next < text.length && text[next] == '\n'
}

private fun findUnescapedSeq(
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

private fun findInlineDollarClose(text: String, start: Int): Pair<Int, Int>? {
    if (start >= text.length || text[start].isAsciiSpace()) return null
    var pos = start
    while (pos < text.length) {
        if (hasBlankLine(text, pos)) return null
        if (text[pos] == '\\') {
            pos += 2
            continue
        }
        if (text[pos] == '$') {
            val next = text.getOrNull(pos + 1)
            if (pos == start || text[pos - 1].isAsciiSpace() || next == '$' || next in '0'..'9') {
                return null
            }
            return pos to (pos + 1)
        }
        pos++
    }
    return null
}

private fun renderSpokenSlice(input: String, out: StringBuilder) {
    val len = input.length
    var i = 0
    while (i < len) {
        val ch = input[i]
        if (ch == '\\') {
            if (i + 1 >= len) break
            val next = input[i + 1]
            if (next == '\\') {
                out.append(", ")
                i += 2
                continue
            }
            if (!next.isAsciiLetter()) {
                when (next) {
                    ',', ';', ':', ' ' -> out.append(' ')
                    '!' -> {}
                    '%', '$', '#', '&', '_', '{', '}' -> out.append(next)
                }
                i += 2
                continue
            }
            val nameStart = i + 1
            var nameEnd = nameStart
            while (nameEnd < len && input[nameEnd].isAsciiLetter()) nameEnd++
            val cmd = input.substring(nameStart, nameEnd)
            i = nameEnd

            when (cmd) {
                "frac", "dfrac", "tfrac" -> {
                    val num = takeGroup(input, i)
                    val den = num?.let { takeGroup(input, it.second) }
                    if (num != null && den != null) {
                        renderSpokenSlice(num.first, out)
                        out.append(" / ")
                        renderSpokenSlice(den.first, out)
                        i = den.second
                        continue
                    }
                }
                "sqrt" -> {
                    val rad = takeGroup(input, skipOptionalBracket(input, i))
                    if (rad != null) {
                        out.append("√(")
                        renderSpokenSlice(rad.first, out)
                        out.append(')')
                        i = rad.second
                        continue
                    }
                }
                "begin", "end" -> {
                    val group = takeGroup(input, i)
                    if (group != null) {
                        out.append(' ')
                        i = group.second
                        continue
                    }
                }
                "text", "textrm", "textbf", "textit", "mathbf", "mathrm", "mathit",
                "mathsf", "mathtt", "mathbb", "mathcal", "operatorname", "boxed",
                -> {
                    val group = takeGroup(input, i)
                    if (group != null) {
                        renderSpokenSlice(group.first, out)
                        i = group.second
                        continue
                    }
                }
                "left", "right", "big", "Big", "bigg", "Bigg", "displaystyle",
                "textstyle", "scriptstyle", "limits", "nolimits",
                -> {}
                "quad", "qquad" -> out.append(' ')
                else -> {
                    val symbol = mathSymbol(cmd)
                    if (symbol != null) {
                        out.append(symbol)
                    } else {
                        out.append(' ').append(cmd).append(' ')
                    }
                }
            }
            continue
        }
        when (ch) {
            '{', '}' -> {}
            '&' -> out.append(' ')
            else -> out.append(ch)
        }
        i++
    }
}

private fun skipSpaces(input: String, start: Int): Int {
    var pos = start
    while (pos < input.length && input[pos].isAsciiSpace()) pos++
    return pos
}

private fun skipOptionalBracket(input: String, start: Int): Int {
    val pos = skipSpaces(input, start)
    if (pos >= input.length || input[pos] != '[') return pos
    val close = input.indexOf(']', pos + 1)
    return if (close < 0) pos else close + 1
}

private fun takeGroup(input: String, startPos: Int): Pair<String, Int>? {
    val start = skipSpaces(input, startPos)
    if (start >= input.length || input[start] != '{') return null
    var depth = 0
    var i = start
    while (i < input.length) {
        if (input[i] == '\\') {
            i += 2
            continue
        }
        if (input[i] == '{') {
            depth++
        } else if (input[i] == '}') {
            depth--
            if (depth == 0) {
                return input.substring(start + 1, i) to (i + 1)
            }
        }
        i++
    }
    return null
}

private fun mathSymbol(cmd: String): String? = when (cmd) {
    "times" -> " × "
    "cdot" -> " · "
    "div" -> " ÷ "
    "pm" -> " ± "
    "mp" -> " ∓ "
    "approx" -> " ≈ "
    "neq", "ne" -> " ≠ "
    "leq", "le" -> " ≤ "
    "geq", "ge" -> " ≥ "
    "infty" -> "∞"
    "to", "rightarrow" -> " → "
    "leftarrow" -> " ← "
    "Rightarrow" -> " ⇒ "
    "pi" -> "π"
    "alpha" -> "α"
    "beta" -> "β"
    "gamma" -> "γ"
    "delta" -> "δ"
    "Delta" -> "Δ"
    "theta" -> "θ"
    "lambda" -> "λ"
    "mu" -> "μ"
    "sigma" -> "σ"
    "Sigma" -> "Σ"
    "omega" -> "ω"
    "Omega" -> "Ω"
    "sum" -> "∑"
    "int" -> "∫"
    "partial" -> "∂"
    "circ", "degree" -> "°"
    else -> null
}

private fun escapeHtmlText(text: String): String = buildString(text.length) {
    for (ch in text) {
        when (ch) {
            '&' -> append("&amp;")
            '<' -> append("&lt;")
            '>' -> append("&gt;")
            '"' -> append("&quot;")
            '\'' -> append("&#39;")
            else -> append(ch)
        }
    }
}

private fun Char.isAsciiSpace(): Boolean = this == ' ' || this == '\t' || this == '\n' || this == '\r'
private fun Char.isAsciiLetter(): Boolean = this in 'a'..'z' || this in 'A'..'Z'
