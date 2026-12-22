package dev.screengoated.toolbox.mobile.preset

private const val OPENING = "[TEXT]"
private const val CLOSING = "[/TEXT]"

/**
 * A text request with the user's text marked, so that a model works on the text instead of
 * answering or obeying it. A request that [expectsJson] owns its input format and is sent
 * unchanged. So is text without an instruction, which is itself the request.
 *
 * The marks do not look like HTML on purpose: models repeated `<text>` tags around an answer
 * whose text was itself markup.
 */
internal class PresetTextPrompt(instruction: String, text: String, expectsJson: Boolean = false) {
    private val marked = !expectsJson && instruction.isNotBlank() && text.isNotBlank()
    private val removable = marked && OPENING !in text && CLOSING !in text

    /** The start of an answer, for as long as it may still become the opening mark. */
    private var held: String? = if (removable) "" else null

    val markedText: String = if (marked) "$OPENING\n$text\n$CLOSING" else text

    /**
     * Returns what can be shown of a streamed chunk without marks that the model copied. The
     * final answer replaces the streamed one, so only the opening mark is handled here.
     */
    fun observe(chunk: String): String {
        val restarted = chunk.startsWith(TextApiClient.WIPE_SIGNAL)
        if (restarted && removable) held = ""
        val received = (held ?: return chunk) + chunk.removePrefix(TextApiClient.WIPE_SIGNAL)
        val start = received.trimStart()
        val visible = when {
            start.startsWith(OPENING) -> start.removePrefix(OPENING).trimStart()
            OPENING.startsWith(start) -> ""
            else -> received
        }
        held = received.takeIf { visible.isEmpty() }
        return if (restarted) TextApiClient.WIPE_SIGNAL + visible else visible
    }

    fun finish(answer: String): String {
        val start = answer.trimStart()
        if (!removable || !start.startsWith(OPENING)) return answer
        return start.removePrefix(OPENING).trim().removeSuffix(CLOSING).trimEnd()
    }
}
