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

private data class OpenFence(
    val marker: Char,
    val count: Int,
    val quoteDepth: Int,
    val containerIndent: Int,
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
            val parsed = parsePlaceholderTokenAt(input, pos, prefix)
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
    var fence: OpenFence? = null
    var activeQuoteDepth = 0
    val listIndents = ArrayDeque<Int>()
    var inIndentedCodeQuote = 0
    var inIndentedCodeIndent: Int? = null
    var canStartIndentedCode = true
    var inTableBlock = false
    var lineIsTable = false
    var currentQuoteDepth = 0
    var currentListBase = 0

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
            val (quoteDepth, inner) = stripQuotePrefix(line)
            val vis = visualIndent(inner)
            val content = inner.trimStart(' ', '\t')

            val openFence = fence
            if (openFence != null) {
                val containerEnded = quoteDepth < openFence.quoteDepth ||
                    (content.isNotEmpty() && quoteDepth == openFence.quoteDepth && vis < openFence.containerIndent)
                if (containerEnded) {
                    fence = null
                } else {
                    if (quoteDepth == openFence.quoteDepth &&
                        vis >= openFence.containerIndent &&
                        vis <= openFence.containerIndent + 3 &&
                        isFenceCloser(content, openFence.marker, openFence.count)
                    ) {
                        fence = null
                    }
                    out.append(markdown, i, lineEnd)
                    i = lineEnd
                    continue
                }
            }

            val codeIndent = inIndentedCodeIndent
            if (codeIndent != null) {
                if (quoteDepth == inIndentedCodeQuote && (content.isEmpty() || vis >= codeIndent)) {
                    out.append(markdown, i, lineEnd)
                    i = lineEnd
                    continue
                }
                inIndentedCodeIndent = null
            }

            if (content.isEmpty()) {
                canStartIndentedCode = true
                inTableBlock = false
                lineIsTable = false
                if (quoteDepth < activeQuoteDepth) {
                    listIndents.clear()
                    activeQuoteDepth = quoteDepth
                }
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            if (quoteDepth != activeQuoteDepth) {
                listIndents.clear()
                if (quoteDepth > activeQuoteDepth) {
                    canStartIndentedCode = true
                }
                activeQuoteDepth = quoteDepth
            }

            while (listIndents.isNotEmpty() && vis < listIndents.last()) {
                listIndents.removeLast()
            }
            val listBase = listIndents.lastOrNull() ?: 0

            if (canStartIndentedCode && vis >= listBase + 4) {
                inIndentedCodeQuote = quoteDepth
                inIndentedCodeIndent = listBase + 4
                canStartIndentedCode = false
                inTableBlock = false
                lineIsTable = false
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            canStartIndentedCode = false

            if (vis <= listBase + 3) {
                val listMatch = listItemContentIndent(inner, vis)
                if (listMatch != null) {
                    listIndents.addLast(listMatch.first)
                    val inlineFence = parseFenceOpener(listMatch.second)
                    if (inlineFence != null) {
                        fence = OpenFence(inlineFence.first, inlineFence.second, quoteDepth, listMatch.first)
                        inTableBlock = false
                        lineIsTable = false
                        out.append(markdown, i, lineEnd)
                        i = lineEnd
                        continue
                    }
                }
            }

            if (vis <= listBase + 3) {
                val opened = parseFenceOpener(content)
                if (opened != null) {
                    fence = OpenFence(opened.first, opened.second, quoteDepth, listBase)
                    inTableBlock = false
                    lineIsTable = false
                    out.append(markdown, i, lineEnd)
                    i = lineEnd
                    continue
                }
            }

            if (quoteDepth == 0 && vis <= 3 && isLinkReferenceDefinition(content)) {
                inTableBlock = false
                lineIsTable = false
                out.append(markdown, i, lineEnd)
                i = lineEnd
                continue
            }

            val nextLineIsSep = lineEnd < len && run {
                val nextNl = markdown.indexOf('\n', lineEnd)
                val nextEnd = if (nextNl < 0) len else nextNl + 1
                val nextLine = markdown.substring(lineEnd, nextEnd).trimEnd('\r', '\n')
                val (nextQd, nextInner) = stripQuotePrefix(nextLine)
                nextQd == quoteDepth && isTableSeparatorLine(nextInner)
            }
            if (isTableSeparatorLine(inner) || nextLineIsSep) {
                inTableBlock = true
            } else if ('|' !in inner) {
                inTableBlock = false
            }
            val trimmed = content.trimEnd()
            lineIsTable = inTableBlock || trimmed.startsWith('|') || trimmed.endsWith('|')
            currentQuoteDepth = quoteDepth
            currentListBase = listIndents.lastOrNull() ?: 0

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
                val blockOpen = !lineIsTable && atBlockPrefix(markdown.substring(lineStart, i))
                val sameLine = findSameLineSeq(markdown, i + 2, "\\]", lineIsTable)
                val matched: Pair<Int, String>? = if (sameLine != null) {
                    val tex = markdown.substring(i + 2, sameLine.first).trim()
                    if (isValidBackslashMathTex(tex)) sameLine.second to tex else null
                } else if (blockOpen) {
                    findMultilineDisplayClose(markdown, i + 2, "\\]", currentQuoteDepth, currentListBase)
                        ?.takeIf { isValidBackslashMathTex(it.second) }
                } else {
                    null
                }
                if (matched != null) {
                    pushSpan(display = true, tex = matched.second, raw = markdown.substring(i, matched.first))
                    advanceLineTracking(i, matched.first)
                    i = matched.first
                    continue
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
                val blockOpen = !lineIsTable && atBlockPrefix(markdown.substring(lineStart, i))
                val matched: Pair<Int, String>? = if (blockOpen) {
                    val sameLine = findSameLineSeq(markdown, i + 2, "$$", lineIsTable = false)
                    if (sameLine != null) {
                        val tex = markdown.substring(i + 2, sameLine.first).trim()
                        if (isValidDisplayMathTex(tex)) sameLine.second to tex else null
                    } else {
                        findMultilineDisplayClose(markdown, i + 2, "$$", currentQuoteDepth, currentListBase)
                            ?.takeIf { isValidDisplayMathTex(it.second) }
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
    var literalDepth = 0

    while (i < html.length) {
        val ch = html[i]
        if (!inTag && ch == '<') {
            val tagEnd = html.indexOf('>', i + 1)
            if (tagEnd > i) {
                literalDepth = updateHtmlLiteralDepth(html.substring(i, tagEnd + 1), literalDepth)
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
            val parsed = parsePlaceholderTokenAt(html, i, protected.prefix)
            if (parsed != null) {
                val span = protected.spans.getOrNull(parsed.first)
                if (span != null) {
                    if (inTag || literalDepth > 0) {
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

internal fun parsePlaceholderTokenAt(text: String, start: Int, prefix: String): Pair<Int, Int>? {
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
