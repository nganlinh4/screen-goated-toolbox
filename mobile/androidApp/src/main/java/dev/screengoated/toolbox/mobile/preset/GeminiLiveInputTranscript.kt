package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.live.TranscriptionDelivery

/**
 * The transcript of one preset Gemini Live input. A dedicated SMART session
 * revises one document per provider session through [delivery], which keeps
 * earlier sessions' text as an immutable base; other models append each
 * final. [finalTranscript] is the text a stop returns.
 */
internal class GeminiLiveInputTranscript(
    private val dedicated: Boolean,
    private val delivery: TranscriptionDelivery?,
    private val transcript: StringBuilder,
    private val finalTranscript: StringBuilder,
    private val onInterim: (String) -> Unit,
    private val onChunk: (String) -> Unit,
) {
    init {
        require(!dedicated || delivery != null)
    }

    val text: String get() = finalTranscript.toString()

    /** Applies one frame's transcripts; true when a final arrived, which extends the stop's wait. */
    fun apply(final: String?, interim: String?): Boolean {
        if (dedicated) return applyDocument(requireNotNull(delivery), final, interim)
        if (final == null && !interim.isNullOrBlank()) {
            val prefix = transcript.toString()
            onInterim(
                if (prefix.isNotEmpty() && !prefix.last().isWhitespace() && !interim.first().isWhitespace()) {
                    " $interim"
                } else if (prefix.isEmpty()) {
                    interim.trimStart()
                } else {
                    interim
                },
            )
        }
        if (final.isNullOrBlank()) return false
        val delta = appendTranscriptSegment(transcript, final)
        if (delta.isNotEmpty()) {
            finalTranscript.clear()
            finalTranscript.append(transcript)
            onChunk(delta)
        }
        return true
    }

    /** A reconnect starts an empty provider document; the text it settles is final. */
    fun startProviderSession() {
        if (!dedicated) return
        val delivery = requireNotNull(delivery)
        synchronized(delivery) {
            val settled = delivery.startProviderSession()
            if (settled.isNotEmpty()) onChunk(settled)
        }
    }

    /** The stop keeps the visible text, including an unfinished phrase, and returns the whole transcript. */
    fun finish(): String {
        if (!dedicated) return text
        val delivery = requireNotNull(delivery)
        synchronized(delivery) {
            val settled = delivery.finishPending()
            if (settled.isNotEmpty()) onChunk(settled)
            finalTranscript.clear()
            finalTranscript.append(delivery.committed)
        }
        return text
    }

    // SMART finals replace the whole session document; destinations revise the
    // session text as one draft until the stop commits it.
    private fun applyDocument(delivery: TranscriptionDelivery, final: String?, interim: String?): Boolean {
        synchronized(delivery) {
            if (delivery.finished) return false
            if (final != null) {
                delivery.update(final, true)
                transcript.clear()
                transcript.append(delivery.committed)
                finalTranscript.clear()
                finalTranscript.append(delivery.committed)
                onInterim(delivery.sessionText())
                return true
            }
            if (interim != null && delivery.update(interim, false)) onInterim(delivery.sessionText())
            return false
        }
    }

    private fun appendTranscriptSegment(transcript: StringBuilder, text: String): String {
        val delta = when {
            transcript.isEmpty() -> text.trimStart()
            text.startsWith(transcript.toString()) -> text.removePrefix(transcript.toString())
            transcript.last().isWhitespace() || text.first().isWhitespace() -> text
            else -> " $text"
        }
        transcript.append(delta)
        return delta
    }
}
