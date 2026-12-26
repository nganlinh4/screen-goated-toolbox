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
    var lineStart = 0
    var atLineStart = true
    var fenceMarker = '\u0000'
    var fenceLen = 0
    val listIndents = ArrayDeque<Int>()
    var inIndentedCode: Int? = null
    var canStartIndentedCode = true
    var inTableBlock = false
    var lineIsTable = false

    fun pushSpan(display: Boolean, tex: String, raw: String) {
        val idx = spans.size
        spans.add(MarkdownMathSpan(display = display, tex = tex, raw = raw))
        out.append(prefix).append(idx).append('E')
    }

    fun advanceLineTracking(from: Int, to: Int) {
        val lastNl = markdown.lastIndexOf('\n', to - 1)
        if (lastNl >= from) {
            lineStart = lastNl + 1
            atLineStart = lastNl + 1 == to
        }
    }

    while (i < len) {
        if (atLineStart) {
            lineStart = i
            val nl = markdown.indexOf('\n', i)
            val lineEnd = if (nl < 0) len else nl + 1
            val line = markdown.substring(i, lineEnd).trimEnd('\r', '\n')
            val vis = visualIndent(line)
            val content = line.trimStart(' ', '\t')

            if (fenceLen > 0) {
                var run = 0
                while (run < content.length && content[run] == fenceMarker) run++
                if (vis <= 3 && run >= fenceLen && content.substring(run).isBlank()) {
                    fenceLen = 0
                    fenceMarker = '\u0000'
                }
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            val codeIndent = inIndentedCode
            if (codeIndent != null) {
                if (content.isEmpty() || vis >= codeIndent) {
                    out.append(markdown, i, lineEnd)
                    i = lineEnd
                    continue
                }
                inIndentedCode = null
            }

            if (content.isEmpty()) {
                canStartIndentedCode = true
                inTableBlock = false
                lineIsTable = false
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            while (listIndents.isNotEmpty() && vis < listIndents.last()) {
                listIndents.removeLast()
            }
            val listBase = listIndents.lastOrNull() ?: 0

            if (canStartIndentedCode && vis >= listBase + 4) {
                inIndentedCode = listBase + 4
                canStartIndentedCode = false
                inTableBlock = false
                lineIsTable = false
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            canStartIndentedCode = false

            if (vis <= listBase + 3) {
                listItemContentIndent(line, vis)?.let { listIndents.addLast(it) }
            }

            if (vis <= listBase + 3 && content.isNotEmpty() && (content[0] == '`' || content[0] == '~')) {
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

            if (vis <= 3 && isLinkReferenceDefinition(content)) {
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
                advanceLineTracking(i, close)
                i = close
            } else {
                out.append(markdown, i, i + run)
                i += run
            }
            continue
        }

        if (ch == ']' && i + 1 < len && markdown[i + 1] == '(') {
            val end = findLinkDestClose(markdown, i + 2)
            if (end != null) {
                out.append(markdown, i, end)
                advanceLineTracking(i, end)
                i = end
                continue
            }
        }

        if (ch == '<') {
            val end = findHtmlOrAutolinkEnd(markdown, i)
            if (end != null) {
                out.append(markdown, i, end)
                advanceLineTracking(i, end)
                i = end
                continue
            }
        }

        if (ch == '\\' && i + 1 < len) {
            if (markdown[i + 1] == '[') {
                val blockOpen = atBlockPrefix(markdown.substring(lineStart, i))
                val found = if (blockOpen) {
                    findUnescapedSeq(markdown, i + 2, "\\]", allowBlankLines = true)
                } else {
                    findSameLineSeq(markdown, i + 2, "\\]", lineIsTable)
                }
                if (found != null) {
                    val tex = markdown.substring(i + 2, found.first).trim()
                    if (isValidBackslashMathTex(tex)) {
                        pushSpan(display = true, tex = tex, raw = markdown.substring(i, found.second))
                        advanceLineTracking(i, found.second)
                        i = found.second
                        continue
                    }
                }
            }
            if (markdown[i + 1] == '(') {
                val found = findSameLineSeq(markdown, i + 2, "\\)", lineIsTable)
                if (found != null) {
                    val tex = markdown.substring(i + 2, found.first).trim()
                    if (isValidBackslashMathTex(tex)) {
                        pushSpan(display = false, tex = tex, raw = markdown.substring(i, found.second))
                        i = found.second
                        continue
                    }
                }
            }
            val proseSym = proseMathSymbol(markdown, i)
            if (proseSym != null) {
                out.append(proseSym.first)
                i = proseSym.second
                continue
            }
            val nextLen = Character.charCount(markdown.codePointAt(i + 1))
            val step = 1 + nextLen
            out.append(markdown, i, i + step)
            advanceLineTracking(i, i + step)
            i += step
            continue
        }

        if (ch == '$') {
            var run = 0
            while (i + run < len && markdown[i + run] == '$') run++
            if (run == 2) {
                val blockOpen = atBlockPrefix(markdown.substring(lineStart, i))
                val matched: Pair<Int, String>? = if (blockOpen) {
                    val sameLine = findSameLineSeq(markdown, i + 2, "$$", lineIsTable)
                    if (sameLine != null) {
                        val tex = markdown.substring(i + 2, sameLine.first).trim()
                        if (isValidDisplayMathTex(tex)) sameLine.second to tex else null
                    } else {
                        val multiLine = findLineEndSeq(markdown, i + 2, "$$")
                        if (multiLine != null) {
                            val tex = markdown.substring(i + 2, multiLine.first).trim()
                            if (isValidDisplayMathTex(tex)) multiLine.second to tex else null
                        } else {
                            null
                        }
                    }
                } else {
                    val sameLine = findSameLineSeq(markdown, i + 2, "$$", lineIsTable)
                    if (sameLine != null) {
                        val tex = markdown.substring(i + 2, sameLine.first).trim()
                        if (tex.isNotEmpty() && isValidInlineDollarTex(tex)) sameLine.second to tex else null
                    } else {
                        null
                    }
                }
                if (matched != null) {
                    pushSpan(display = true, tex = matched.second, raw = markdown.substring(i, matched.first))
                    advanceLineTracking(i, matched.first)
                    i = matched.first
                    continue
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
            val found = findInlineDollarClose(markdown, i, lineIsTable)
            if (found != null) {
                val tex = markdown.substring(i + 1, found.first)
                if (tex.isNotEmpty()) {
                    pushSpan(display = false, tex = tex, raw = markdown.substring(i, found.second))
                    i = found.second
                    continue
                }
            }
            out.append('$')
            i++
            continue
        }

        val chLen = Character.charCount(markdown.codePointAt(i))
        out.append(markdown, i, i + chLen)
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
