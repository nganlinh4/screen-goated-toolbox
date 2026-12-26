package dev.screengoated.toolbox.mobile.preset

/**
 * Unified CommonMark container stack (`Quote` / `ListItem`), fence/table block
 * classifiers, and container-bounded multiline display math closing.
 * Windows canonical source: `src/overlay/result/markdown_view/math_container.rs`.
 */
internal sealed class MarkdownContainer {
    data object Quote : MarkdownContainer()
    data class ListItem(val contentIndent: Int) : MarkdownContainer()
}

internal data class LineCursor(
    val slice: String,
    val offset: Int,
    val padSpaces: Int,
    val col: Int,
) {
    fun leadingIndent(): Int {
        var extra = padSpaces
        var c = col
        for (ch in slice) {
            when (ch) {
                ' ' -> {
                    extra++
                    c++
                }
                '\t' -> {
                    val step = 4 - (c % 4)
                    extra += step
                    c += step
                }
                else -> break
            }
        }
        return extra
    }

    fun content(): String = slice.trimStart(' ', '\t')

    fun consumeColumns(required: Int): LineCursor? {
        if (padSpaces >= required) {
            return copy(padSpaces = padSpaces - required)
        }
        var need = required - padSpaces
        var c = col
        var idx = 0
        while (idx < slice.length && need > 0) {
            when (slice[idx]) {
                ' ' -> {
                    need--
                    c++
                    idx++
                }
                '\t' -> {
                    val step = 4 - (c % 4)
                    c += step
                    idx++
                    if (step >= need) {
                        return LineCursor(slice.substring(idx), offset + idx, step - need, c)
                    }
                    need -= step
                }
                else -> return null
            }
        }
        return if (need == 0) LineCursor(slice.substring(idx), offset + idx, 0, c) else null
    }

    fun consumeQuote(): LineCursor? {
        if (leadingIndent() > 3) return null
        var c = col
        var idx = 0
        while (idx < slice.length) {
            when (slice[idx]) {
                ' ' -> {
                    c++
                    idx++
                }
                '\t' -> {
                    c += 4 - (c % 4)
                    idx++
                }
                else -> break
            }
        }
        if (idx >= slice.length || slice[idx] != '>') return null
        idx++
        c++
        var pad = 0
        if (idx < slice.length) {
            when (slice[idx]) {
                ' ' -> {
                    idx++
                    c++
                }
                '\t' -> {
                    val step = 4 - (c % 4)
                    idx++
                    c += step
                    pad = step - 1
                }
            }
        }
        return LineCursor(slice.substring(idx), offset + idx, pad, c)
    }

    fun consumeListItem(): Pair<Int, LineCursor>? {
        val indent = leadingIndent()
        if (indent > 3) return null
        var c = col
        var idx = 0
        while (idx < slice.length) {
            when (slice[idx]) {
                ' ' -> {
                    c++
                    idx++
                }
                '\t' -> {
                    c += 4 - (c % 4)
                    idx++
                }
                else -> break
            }
        }
        val content = slice.substring(idx)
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
        idx += markerLen
        c += markerLen
        if (idx >= slice.length) {
            return (indent + markerLen + 1) to LineCursor("", offset + idx, 0, c)
        }
        if (slice[idx] != ' ' && slice[idx] != '\t') return null

        val startCol = c
        var gapEnd = idx
        var gapCol = c
        while (gapEnd < slice.length) {
            when (slice[gapEnd]) {
                ' ' -> {
                    gapCol++
                    gapEnd++
                }
                '\t' -> {
                    gapCol += 4 - (gapCol % 4)
                    gapEnd++
                }
                else -> break
            }
        }
        val gap = gapCol - startCol
        val afterEmpty = gapEnd == slice.length
        return if (afterEmpty || gap > 4) {
            val nextIdx = idx + 1
            val nextCol: Int
            val pad: Int
            if (slice[idx] == ' ') {
                nextCol = c + 1
                pad = 0
            } else {
                val step = 4 - (c % 4)
                nextCol = c + step
                pad = step - 1
            }
            (indent + markerLen + 1) to LineCursor(slice.substring(nextIdx), offset + nextIdx, pad, nextCol)
        } else {
            (indent + markerLen + gap) to LineCursor(slice.substring(gapEnd), offset + gapEnd, 0, gapCol)
        }
    }
}

internal fun matchContainers(line: String, open: List<MarkdownContainer>): Pair<Int, LineCursor> {
    var cur = LineCursor(line, 0, 0, 0)
    var matched = 0
    for (container in open) {
        when (container) {
            MarkdownContainer.Quote -> {
                val next = cur.consumeQuote() ?: break
                cur = next
                matched++
            }
            is MarkdownContainer.ListItem -> {
                if (cur.content().isEmpty()) {
                    cur = LineCursor("", line.length, 0, cur.col)
                    matched++
                } else {
                    val next = cur.consumeColumns(container.contentIndent) ?: break
                    cur = next
                    matched++
                }
            }
        }
    }
    return matched to cur
}

internal fun openContainers(start: LineCursor): Pair<List<MarkdownContainer>, LineCursor> {
    var cur = start
    val opened = mutableListOf<MarkdownContainer>()
    while (true) {
        val q = cur.consumeQuote()
        if (q != null) {
            opened.add(MarkdownContainer.Quote)
            cur = q
            continue
        }
        val li = cur.consumeListItem()
        if (li != null) {
            opened.add(MarkdownContainer.ListItem(li.first))
            cur = li.second
            continue
        }
        break
    }
    return opened to cur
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

internal fun isTableSeparatorLine(line: String): Boolean {
    val trimmed = line.trim()
    if (trimmed.isEmpty() || '|' !in trimmed || '-' !in trimmed) return false
    return trimmed.all { it == '|' || it == '-' || it == ':' || it == ' ' || it == '\t' }
}

internal fun nextLineIsTableSeparator(nextLine: String, containers: List<MarkdownContainer>): Boolean {
    val (matched, after) = matchContainers(nextLine, containers)
    if (matched != containers.size) return false
    val (opened, inner) = openContainers(after)
    return opened.isEmpty() && isTableSeparatorLine(inner.slice)
}

internal fun findMultilineDisplayClose(
    markdown: String,
    bodyStart: Int,
    delim: String,
    openerContainers: List<MarkdownContainer>,
): Pair<Int, String>? {
    val len = markdown.length
    val firstNl = markdown.indexOf('\n', bodyStart)
    if (firstNl < 0) return null
    val firstLineRest = markdown.substring(bodyStart, firstNl).trimEnd('\r')
    if (delim == "\\]" && containsUnescapedSeq(firstLineRest, "\\[")) return null

    val openerDepth = openerContainers.size
    val scanContainers = openerContainers.toMutableList()
    val texLines = mutableListOf(firstLineRest)

    var pos = firstNl + 1
    while (pos < len) {
        val nl = markdown.indexOf('\n', pos)
        val lineEnd = if (nl < 0) len else nl + 1
        val rawLine = markdown.substring(pos, lineEnd).trimEnd('\r', '\n')

        val (openerMatched, openerCur) = matchContainers(rawLine, openerContainers)
        if (openerMatched < openerDepth) return null

        val (matched, afterMatched) = matchContainers(rawLine, scanContainers)
        val targetSize = maxOf(matched, openerDepth)
        while (scanContainers.size > targetSize) scanContainers.removeAt(scanContainers.lastIndex)

        if (afterMatched.content().isEmpty()) {
            texLines.add("")
            pos = lineEnd
            continue
        }

        val (opened, innerCur) = openContainers(afterMatched)
        val effectiveDepth = scanContainers.size + opened.size

        if (innerCur.leadingIndent() <= 3 && parseFenceOpener(innerCur.content()) != null) {
            return null
        }

        val tableContainers = ArrayList<MarkdownContainer>(effectiveDepth).apply {
            addAll(scanContainers)
            addAll(opened)
        }
        val nextIsSep = lineEnd < len && run {
            val nextNl = markdown.indexOf('\n', lineEnd)
            val nextEnd = if (nextNl < 0) len else nextNl + 1
            val nextLine = markdown.substring(lineEnd, nextEnd).trimEnd('\r', '\n')
            nextLineIsTableSeparator(nextLine, tableContainers)
        }
        if (isTableSeparatorLine(innerCur.slice) || nextIsSep) return null

        if (effectiveDepth == openerDepth) {
            val inner = openerCur.slice
            val innerOffset = pos + openerCur.offset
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
        } else {
            scanContainers.addAll(opened)
        }

        texLines.add(openerCur.slice)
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
