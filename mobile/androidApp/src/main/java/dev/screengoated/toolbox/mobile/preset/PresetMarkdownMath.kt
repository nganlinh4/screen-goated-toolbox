package dev.screengoated.toolbox.mobile.preset

/**
 * LaTeX math detection for Markdown result rendering and spoken text.
 * Windows canonical source: `src/overlay/result/markdown_view/math.rs`.
 */
internal data class MarkdownMathSpan(
    val display: Boolean,
    val tex: String,
    val raw: String,
)

internal data class ProtectedMarkdownMath(
    val text: String,
    val spans: List<MarkdownMathSpan>,
    val prefix: String,
) {
    val isEmpty: Boolean get() = spans.isEmpty()

    fun expandPlaceholders(
        input: String,
        onProse: (String) -> Unit,
        onSpan: (MarkdownMathSpan) -> Unit,
    ) {
        if (isEmpty || prefix !in input) {
            if (input.isNotEmpty()) onProse(input)
            return
        }
        var i = 0
        while (i < input.length) {
            val pos = input.indexOf(prefix, i)
            if (pos < 0) {
                if (i < input.length) onProse(input.substring(i))
                break
            }
            if (pos > i) onProse(input.substring(i, pos))
            val parsed = parsePlaceholderAt(input, pos, prefix)
            val span = parsed?.let { spans.getOrNull(it.first) }
            if (parsed != null && span != null) {
                onSpan(span)
                i = pos + parsed.second
            } else {
                onProse(prefix)
                i = pos + prefix.length
            }
        }
    }

    fun restoreRaw(input: String): String {
        if (isEmpty || prefix !in input) return input
        val out = StringBuilder(input.length)
        expandPlaceholders(input, onProse = { out.append(it) }, onSpan = { out.append(it.raw) })
        return out.toString()
    }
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
    var atLineIndent = true
    var fenceMarker = '\u0000'
    var fenceLen = 0
    var inIndentedCode = false
    var canStartIndentedCode = true
    var lastNonblankWasList = false
    var inTableBlock = false
    var lineIsTable = false

    fun pushSpan(display: Boolean, tex: String, raw: String) {
        val idx = spans.size
        spans.add(MarkdownMathSpan(display = display, tex = tex, raw = raw))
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

            if (inIndentedCode) {
                if (content.isEmpty() || indent >= 4 || line.startsWith('\t')) {
                    out.append(markdown, i, lineEnd)
                    i = lineEnd
                    continue
                }
                inIndentedCode = false
            }

            if (content.isEmpty()) {
                canStartIndentedCode = !lastNonblankWasList
                inTableBlock = false
                lineIsTable = false
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            if (canStartIndentedCode && (indent >= 4 || line.startsWith('\t'))) {
                inIndentedCode = true
                canStartIndentedCode = false
                inTableBlock = false
                lineIsTable = false
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            canStartIndentedCode = false
            lastNonblankWasList = startsListItem(content)

            if (indent <= 3 && content.isNotEmpty() && (content[0] == '`' || content[0] == '~')) {
                val marker = content[0]
                var run = 0
                while (run < content.length && content[run] == marker) run++
                if (run >= 3 && (marker == '~' || '`' !in content.substring(run))) {
                    fenceMarker = marker
                    fenceLen = run
                    inTableBlock = false
                    lineIsTable = false
                    out.append(markdown, i, lineEnd)
                    i = lineEnd
                    continue
                }
            }

            if (indent <= 3 && isLinkReferenceDefinition(content)) {
                inTableBlock = false
                lineIsTable = false
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            val nextLineIsSep = lineEnd < len && run {
                val nextNl = markdown.indexOf('\n', lineEnd)
                val nextEnd = if (nextNl < 0) len else nextNl + 1
                isTableSeparatorLine(markdown.substring(lineEnd, nextEnd).trimEnd('\r', '\n'))
            }
            if (isTableSeparatorLine(line) || nextLineIsSep) {
                inTableBlock = true
            } else if ('|' !in line) {
                inTableBlock = false
            }
            val trimmed = content.trimEnd()
            lineIsTable = inTableBlock || trimmed.startsWith('|') || trimmed.endsWith('|')

            atLineStart = false
            atLineIndent = true
        }

        val ch = markdown[i]
        if (ch == '\n') {
            out.append('\n')
            i++
            atLineStart = true
            atLineIndent = true
            continue
        }

        if (ch == ' ' || ch == '\t') {
            out.append(ch)
            i++
            continue
        }

        if (ch == '`') {
            var run = 0
            while (i + run < len && markdown[i + run] == '`') run++
            val close = findClosingTicks(markdown, i + run, run)
            if (close != null) {
                out.append(markdown, i, close)
                atLineStart = close > i && markdown[close - 1] == '\n'
                atLineIndent = atLineStart
                i = close
            } else {
                out.append(markdown, i, i + run)
                atLineIndent = false
                i += run
            }
            continue
        }

        if (ch == ']' && i + 1 < len && markdown[i + 1] == '(') {
            val end = findLinkDestClose(markdown, i + 2)
            if (end != null) {
                out.append(markdown, i, end)
                atLineStart = end > i && markdown[end - 1] == '\n'
                atLineIndent = atLineStart
                i = end
                continue
            }
        }

        if (ch == '<') {
            val end = findHtmlOrAutolinkEnd(markdown, i)
            if (end != null) {
                out.append(markdown, i, end)
                atLineStart = end > i && markdown[end - 1] == '\n'
                atLineIndent = atLineStart
                i = end
                continue
            }
        }

        if (ch == '\\' && i + 1 < len) {
            if (markdown[i + 1] == '[' && atLineIndent) {
                val found = findDisplayBracketClose(markdown, i + 2)
                if (found != null) {
                    val tex = markdown.substring(i + 2, found.first).trim()
                    if (tex.isNotEmpty()) {
                        pushSpan(display = true, tex = tex, raw = markdown.substring(i, found.second))
                        atLineIndent = false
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
                        pushSpan(display = false, tex = tex, raw = markdown.substring(i, found.second))
                        atLineIndent = false
                        i = found.second
                        continue
                    }
                }
            }
            val nextLen = Character.charCount(markdown.codePointAt(i + 1))
            val step = 1 + nextLen
            out.append(markdown, i, i + step)
            atLineStart = markdown[i + step - 1] == '\n'
            atLineIndent = atLineStart
            i += step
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
                        pushSpan(display = true, tex = tex, raw = markdown.substring(i, found.second))
                        atLineIndent = false
                        i = found.second
                        continue
                    }
                }
                out.append("$$")
                atLineIndent = false
                i += 2
                continue
            }
            if (run > 2) {
                out.append(markdown, i, i + run)
                atLineIndent = false
                i += run
                continue
            }
            val found = findInlineDollarClose(markdown, i, lineIsTable)
            if (found != null) {
                val tex = markdown.substring(i + 1, found.first)
                if (tex.isNotEmpty()) {
                    pushSpan(display = false, tex = tex, raw = markdown.substring(i, found.second))
                    atLineIndent = false
                    i = found.second
                    continue
                }
            }
            out.append('$')
            atLineIndent = false
            i++
            continue
        }

        val chLen = Character.charCount(markdown.codePointAt(i))
        out.append(markdown, i, i + chLen)
        atLineIndent = false
        i += chLen
    }

    return ProtectedMarkdownMath(text = out.toString(), spans = spans, prefix = prefix)
}

internal fun restoreMathPlaceholdersInHtml(html: String, protected: ProtectedMarkdownMath): String {
    if (protected.isEmpty || protected.prefix !in html) return html
    val out = StringBuilder(html.length + protected.spans.size * 48)
    var i = 0
    var inTag = false
    var tagQuote = '\u0000'
    var codeDepth = 0

    while (i < html.length) {
        val ch = html[i]
        if (!inTag && ch == '<') {
            if (startsTag(html, i, "code")) {
                codeDepth++
            } else if (html.regionMatches(i, "</code>", 0, 7, ignoreCase = true) && codeDepth > 0) {
                codeDepth--
            }
            inTag = true
            tagQuote = '\u0000'
            out.append(ch)
            i++
            continue
        }
        if (inTag) {
            if (tagQuote != '\u0000') {
                if (ch == tagQuote) tagQuote = '\u0000'
            } else if (ch == '"' || ch == '\'') {
                tagQuote = ch
            } else if (ch == '>') {
                inTag = false
            }
        }
        if (html.startsWith(protected.prefix, i)) {
            val parsed = parsePlaceholderAt(html, i, protected.prefix)
            if (parsed != null) {
                val span = protected.spans.getOrNull(parsed.first)
                if (span != null) {
                    if (inTag || codeDepth > 0) {
                        out.append(escapeHtmlText(span.raw))
                    } else {
                        out.append(mathPlaceholderHtml(span))
                    }
                    i += parsed.second
                    continue
                }
            }
        }
        out.append(ch)
        i++
    }
    return out.toString()
}

private fun startsTag(html: String, pos: Int, name: String): Boolean {
    val end = pos + 1 + name.length
    if (end > html.length) return false
    if (!html.regionMatches(pos + 1, name, 0, name.length, ignoreCase = true)) return false
    if (end == html.length) return true
    val next = html[end]
    return next == '>' || next == ' ' || next == '\t' || next == '\n' || next == '/'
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

private fun escapeHtmlText(text: String): String =
    buildString(text.length) {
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
