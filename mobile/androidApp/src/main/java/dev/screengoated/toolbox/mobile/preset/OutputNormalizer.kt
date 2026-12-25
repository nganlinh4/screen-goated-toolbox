package dev.screengoated.toolbox.mobile.preset

private const val FENCE = "```"

/** The names of fences that only wrap an answer. Any other name is that of code, which the user asked for. */
private val WRAPPERS = listOf("markdown", "md", "html")

/**
 * Takes off what models put around an answer: line breaks before it, and a code
 * fence around all of it. Windows: `src/api/output_normalization.rs`.
 */
internal class OutputNormalizer {
    private var started = false

    /** The start of an answer, for as long as it may still become a wrapping fence. */
    private var held = ""

    fun observe(chunk: String): String? {
        if (chunk.startsWith(TextApiClient.WIPE_SIGNAL)) {
            started = false
            held = ""
            return TextApiClient.WIPE_SIGNAL + start(chunk.removePrefix(TextApiClient.WIPE_SIGNAL)).orEmpty()
        }
        return (if (started) chunk else start(chunk))?.takeIf(String::isNotEmpty)
    }

    private fun start(chunk: String): String? {
        held += chunk
        val text = held.trimStart('\r', '\n')
        if (!text.startsWith(FENCE) && FENCE.startsWith(text)) return null
        var shown = text
        if (text.startsWith(FENCE)) {
            val opened = text.removePrefix(FENCE)
            if ('\n' !in opened) {
                if (couldBecomeWrapper(opened)) return null
            } else if (isWrapper(opened.substringBefore('\n'))) {
                shown = opened.substringAfter('\n')
            }
        }
        started = true
        held = ""
        return shown
    }

    fun finish(output: String): String {
        val answer = output.trimStart('\r', '\n')
        return withoutWholeFence(answer) ?: answer
    }
}

private fun isWrapper(name: String): Boolean = name.trim().lowercase() in WRAPPERS

private fun couldBecomeWrapper(start: String): Boolean =
    WRAPPERS.any { it.startsWith(start.trimEnd().lowercase()) }

/** The answer inside one fence that opens on its first line and closes on its last. */
internal fun withoutWholeFence(answer: String): String? {
    val fenced = answer.trimEnd()
    if (!fenced.startsWith(FENCE) || '\n' !in fenced) return null
    val name = fenced.removePrefix(FENCE).substringBefore('\n')
    if (name.isNotBlank() && !isWrapper(name)) return null
    val rest = fenced.substringAfter('\n')
    if (!rest.endsWith(FENCE)) return null
    val body = rest.removeSuffix(FENCE)
    if (body.isNotEmpty() && !body.endsWith('\n')) return null
    var insideCode = false
    for (line in body.lineSequence().map(String::trimStart).filter { it.startsWith(FENCE) }) {
        // The first fence ends here, so it wraps only a part.
        if (!insideCode && line.removePrefix(FENCE).isBlank()) return null
        insideCode = !insideCode
    }
    return body.trimEnd()
}
