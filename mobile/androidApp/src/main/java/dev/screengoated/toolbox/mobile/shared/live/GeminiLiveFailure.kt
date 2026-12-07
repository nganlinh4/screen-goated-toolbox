package dev.screengoated.toolbox.mobile.shared.live

import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.failure.UserFailure
import dev.screengoated.toolbox.mobile.shared.failure.asciiLowercase
import dev.screengoated.toolbox.mobile.shared.failure.kindOfText

/*
 * Whether a Gemini Live failure is worth a reconnect, shared by every Android
 * Live client (Live Translate, realtime transcription, Translation Gummy,
 * Phone Control, TTS). Port of the Windows `src/api/gemini_live/setup_failure.rs`.
 *
 * The shared classifier decides what a failure means. Live adds two facts:
 * Gemini rejects a key or a quota in a close reason rather than an HTTP
 * status, and a failure the classifier cannot place is final only when Gemini
 * itself refused the session (a server error frame, an upgrade refusal, or a
 * protocol-violation close). An unexplained lost connection stays worth a
 * reconnect.
 */

/**
 * What Gemini reported in a Live session: a server error frame (structural
 * `code`/`status`) or a close (code and reason). Its [text] keeps the Windows
 * `ProviderError` shape, so logs and the shared fixture read it the same way.
 */
internal data class GeminiLiveReport(
    val httpStatus: Int? = null,
    val status: String? = null,
    val closeCode: Int? = null,
    val message: String,
) {
    val text: String = buildString {
        append("Gemini")
        httpStatus?.let { append(" HTTP ").append(it) }
        closeCode?.let { append(" closed (code ").append(it).append(')') }
        status?.let { append(' ').append(it) }
        append(": ").append(message)
    }

    /** Its words and codes first, then the structured status for reports whose text names no cause. */
    val kind: FailureKind
        get() = when (val kind = kindOfText(text.asciiLowercase())) {
            FailureKind.OTHER ->
                if (status in OUTAGE_STATUSES) FailureKind.PROVIDER_OUTAGE else FailureKind.OTHER
            else -> kind
        }

    /** Whether reconnecting can clear what Gemini reported. */
    val isTransient: Boolean
        get() = when (val kind = kind) {
            FailureKind.OTHER -> !geminiRefused
            else -> kind.isTransient
        }

    fun userFailure(): UserFailure = UserFailure.fromText(text).let { failure ->
        failure.copy(
            kind = kind,
            provider = "google",
            connectionLost = kind == FailureKind.OFFLINE && failure.connectionLost,
        )
    }

    /** A server error frame or a close for a protocol violation, invalid data or an oversized message. */
    private val geminiRefused: Boolean
        get() = closeCode == null || closeCode in REFUSING_CLOSE_CODES

    companion object {
        fun close(code: Int?, reason: String?): GeminiLiveReport? = code?.let {
            GeminiLiveReport(
                closeCode = it,
                message = reason?.takeIf(String::isNotBlank) ?: "the connection closed without a reason",
            )
        }

        private val OUTAGE_STATUSES = setOf("UNAVAILABLE", "INTERNAL", "ABORTED")
        private val REFUSING_CLOSE_CODES = setOf(1002, 1003, 1007, 1008, 1009)
    }
}

/** The report behind a session failure, when Gemini sent one. */
internal val GeminiLiveSessionFailure.report: GeminiLiveReport?
    get() = when (this) {
        is GeminiLiveSessionFailure.Server -> report
        is GeminiLiveSessionFailure.ClosedBeforeReady -> GeminiLiveReport.close(code, reason)
        else -> null
    }

/**
 * Whether a fresh session can clear a session failure. A server failure
 * carries its own decision (the shared classifier's, or a local limit's);
 * a setup close is judged by its code and reason.
 */
internal fun GeminiLiveSessionFailure.isTransient(): Boolean = when (this) {
    is GeminiLiveSessionFailure.Server -> retryable
    is GeminiLiveSessionFailure.ClosedBeforeReady -> report?.isTransient ?: true
    else -> textIsTransient(GeminiLiveSessionException(this))
}

/** The cause of any Live failure, attributed to Gemini unless its text names another provider. */
internal fun liveUserFailure(error: Throwable): UserFailure =
    error.liveReport()?.userFailure() ?: UserFailure.fromThrowable(error).let { failure ->
        if (failure.provider == null) failure.at("google") else failure
    }

/** Whether reconnecting can clear a Live failure of any origin. */
internal fun liveFailureIsTransient(error: Throwable): Boolean {
    val causes = generateSequence(error) { it.cause }
    causes.firstNotNullOfOrNull { (it as? GeminiLiveSessionException)?.failure }?.let { return it.isTransient() }
    causes.firstNotNullOfOrNull { (it as? GeminiLiveClosed)?.report }?.let { return it.isTransient }
    return textIsTransient(error)
}

private fun textIsTransient(error: Throwable): Boolean {
    val kind = UserFailure.fromThrowable(error).kind
    if (kind != FailureKind.OTHER) return kind.isTransient
    // An upgrade refusal the classifier could not place (408, 429 and 5xx
    // already have kinds) is a client error a retry repeats.
    return generateSequence(error) { it.cause }.none { it is GeminiLiveHttpFailure }
}

/** A typed Gemini report anywhere in the cause chain. */
private fun Throwable.liveReport(): GeminiLiveReport? = generateSequence(this) { it.cause }
    .firstNotNullOfOrNull { cause ->
        when (cause) {
            is GeminiLiveSessionException -> cause.failure.report
            is GeminiLiveClosed -> cause.report
            else -> null
        }
    }

/** A Live session that Gemini closed after setup, keeping its code and reason. */
internal class GeminiLiveClosed(val report: GeminiLiveReport) : java.io.IOException(report.text) {
    companion object {
        /** The close as an error, or a plain lost connection when no close frame arrived. */
        fun of(code: Int?, reason: String?): java.io.IOException =
            GeminiLiveReport.close(code, reason)?.let(::GeminiLiveClosed)
                ?: java.io.IOException("Gemini Live connection closed without a close frame")
    }
}
