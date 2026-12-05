package dev.screengoated.toolbox.mobile.shared.live

/**
 * Port of api/gemini_transcribe/document.rs. SMART live transcription keeps one
 * document per provider session: every final is the complete text so far, with
 * self-corrections and voice edits applied; interims preview only the phrase
 * being spoken. A new provider session starts an empty document, so earlier
 * sessions' text is kept as an immutable base.
 */
internal class TranscriptionDelivery {
    private var base = ""
    private var document = ""
    private var previousDocument = ""
    var interim = ""
        private set
    var finished = false
        private set

    /** Applies one provider frame; returns whether the visible text changed. */
    @Synchronized fun update(raw: String, final: Boolean): Boolean {
        if (finished) return false
        val text = raw.trim()
        if (final) {
            // Only an exact carry-over is a resumed document; anything else is new.
            val continued = previousDocument.takeIf { it.isNotEmpty() && text.startsWith(it) }
                ?.let { text.substring(it.length) }
            document = (continued ?: text).trimStart()
            previousDocument = ""
            interim = ""
            return true
        }
        if (text == interim) return false
        interim = text
        return true
    }

    /** The text this provider session may still revise; destinations replace it whole. */
    @Synchronized fun sessionText(): String = joined(document, interim)

    /** A reconnect starts an empty provider document; returns the text that became final. */
    @Synchronized fun startProviderSession(): String {
        val settled = sessionText()
        base = joined(base, settled)
        previousDocument = document
        document = ""
        interim = ""
        return settled
    }

    /** Normal stop keeps the visible text, including an unfinished phrase. */
    @Synchronized fun finishPending(): String {
        if (finished) return ""
        val settled = startProviderSession()
        finished = true
        return settled
    }

    val committed: String @Synchronized get() = joined(base, document)

    @Synchronized fun display(): String = joined(base, sessionText())

    private fun joined(first: String, second: String): String = when {
        second.isEmpty() -> first
        first.isEmpty() -> second.trimStart()
        first.last().isWhitespace() || second.first().isWhitespace() -> first + second
        else -> "$first $second"
    }
}
