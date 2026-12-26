package dev.screengoated.toolbox.mobile.preset

/**
 * Plain-text expansion of LaTeX math for Read Aloud.
 * Windows canonical source: `src/overlay/result/markdown_view/math_spoken.rs`.
 */
internal fun spokenMath(tex: String): String {
    val out = StringBuilder(tex.length)
    renderSpokenSlice(tex, out)
    return out.toString().trim().replace(Regex("""\s+"""), " ")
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
                val nextLen = Character.charCount(input.codePointAt(i + 1))
                i += 1 + nextLen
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
                    val afterOpt = skipOptionalBracket(input, i)
                    val rad = takeGroup(input, afterOpt)
                    if (rad != null) {
                        out.append("√(")
                        renderSpokenSlice(rad.first, out)
                        out.append(')')
                        i = rad.second
                        continue
                    }
                }
                "begin", "end" -> {
                    val env = takeGroup(input, i)
                    if (env != null) {
                        out.append(' ')
                        i = env.second
                        continue
                    }
                }
                "text", "textrm", "textbf", "textit", "textsf", "texttt", "textnormal",
                "mathbf", "mathrm", "mathit", "mathsf", "mathtt", "mathbb", "mathcal",
                "operatorname", "boxed",
                -> {
                    val inner = takeGroup(input, i)
                    if (inner != null) {
                        renderSpokenSlice(inner.first, out)
                        i = inner.second
                        continue
                    }
                }
                "left", "right", "big", "Big", "bigg", "Bigg", "displaystyle",
                "textstyle", "scriptstyle", "limits", "nolimits",
                -> {}
                "quad", "qquad" -> out.append(' ')
                else -> {
                    val sym = mathSymbol(cmd)
                    if (sym != null) {
                        out.append(sym)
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

private fun skipOptionalBracket(input: String, pos: Int): Int {
    val start = skipSpaces(input, pos)
    if (start >= input.length || input[start] != '[') return start
    val close = input.indexOf(']', start + 1)
    return if (close >= 0) close + 1 else start
}

private fun takeGroup(input: String, pos: Int): Pair<String, Int>? {
    val start = skipSpaces(input, pos)
    if (start >= input.length || input[start] != '{') return null
    var depth = 0
    var i = start
    while (i < input.length) {
        if (input[i] == '\\') {
            val nextLen = if (i + 1 < input.length) Character.charCount(input.codePointAt(i + 1)) else 0
            i += 1 + nextLen
            continue
        }
        if (input[i] == '{') {
            depth++
        } else if (input[i] == '}') {
            depth--
            if (depth == 0) return input.substring(start + 1, i) to (i + 1)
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
