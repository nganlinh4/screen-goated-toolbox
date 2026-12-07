package dev.screengoated.toolbox.mobile.shared.failure

import dev.screengoated.toolbox.mobile.ui.i18n.UserFailureLocale
import dev.screengoated.toolbox.mobile.ui.i18n.apiKeyErrorToastText
import java.io.EOFException
import java.net.SocketException
import java.net.SocketTimeoutException
import java.net.UnknownHostException

/**
 * One answer to "what went wrong, in words the user can act on" — the
 * Android port of the Windows `UserFailure` (`src/user_failure.rs`).
 *
 * ```text
 *  provider HTTP body / Live close / server frame ─┐
 *  device or local failure ───────────────────────┼─► UserFailure { kind, provider, detail }
 *  internal markers (NO_API_KEY:groq, ...) ────────┘        │
 *                                   notice text ◄── text() ─┤
 *                                   retry / give up ◄── kind.isTransient
 * ```
 */
internal data class UserFailure(
    val kind: FailureKind,
    /** Provider key, when known ("google", "groq", ...). */
    val provider: String? = null,
    /** Display name of the model involved, when known. */
    val model: String? = null,
    /** When the app itself paused the model, seconds until it is tried again. */
    val retryAfterSeconds: Long? = null,
    /** The underlying cause on one line, for logs and the [FailureKind.OTHER] hint. */
    val detail: String = "",
    /** An [FailureKind.OFFLINE] connection that was open and dropped, rather than one never made. */
    val connectionLost: Boolean = false,
) {
    /** The same failure, attributed to the provider and model the caller actually used. */
    fun at(provider: String?, model: String? = null): UserFailure = copy(
        provider = provider?.takeIf(String::isNotBlank)?.let(::providerKey) ?: this.provider,
        model = model?.takeIf(String::isNotBlank) ?: this.model,
    )

    /** Notice title and hint in the UI language; [feature] names what failed for unclassified causes. */
    fun text(language: String, feature: String? = null): Pair<String, String> {
        val locale = UserFailureLocale.forLanguage(language)
        val providerName = provider?.let(::providerFullName) ?: "API"
        val target = model ?: providerName
        val wait = retryAfterSeconds?.let { waitText(locale, it) }
        fun fill(template: String) = template
            .replace("{provider}", providerName)
            .replace("{target}", target)
            .replace("{wait}", wait.orEmpty())
        val localServer = provider == "ollama"
        // Credential kinds are neither rate limits nor transient, so the
        // paused-model wording never hides them.
        val pair = when {
            kind == FailureKind.RATE_LIMITED && wait != null -> locale.rateLimitedUntil
            wait != null && kind.isTransient -> locale.pausedUntil
            else -> when (kind) {
                FailureKind.MISSING_KEY -> return credentialText(language, locale.missingKey, ::fill)
                FailureKind.INVALID_KEY -> return credentialText(language, locale.invalidKey, ::fill)
                FailureKind.OTHER ->
                    return locale.otherTitle.replace("{feature}", feature ?: locale.unnamedFeature) to detail
                FailureKind.QUOTA_EXHAUSTED -> locale.quotaExhausted
                FailureKind.RATE_LIMITED -> locale.rateLimited
                FailureKind.MODEL_UNAVAILABLE -> if (localServer) locale.localModelMissing else locale.modelUnavailable
                FailureKind.UNSUPPORTED -> locale.unsupported
                FailureKind.PROVIDER_DISABLED -> locale.providerDisabled
                FailureKind.REGION_UNSUPPORTED -> locale.regionUnsupported
                FailureKind.INPUT_TOO_LARGE -> locale.inputTooLarge
                FailureKind.CONTENT_BLOCKED -> locale.contentBlocked
                FailureKind.OFFLINE -> when {
                    connectionLost -> locale.connectionLost
                    localServer -> locale.localServerOffline
                    else -> locale.offline
                }
                FailureKind.TIMEOUT -> locale.timeout
                FailureKind.PROVIDER_OUTAGE -> locale.providerOutage
                FailureKind.BAD_RESPONSE -> locale.badResponse
                FailureKind.ACCESS_DENIED -> locale.accessDenied
                FailureKind.MICROPHONE_UNAVAILABLE -> locale.microphoneUnavailable
                FailureKind.AUDIO_OUTPUT_UNAVAILABLE -> locale.audioOutputUnavailable
                FailureKind.DISK_FULL -> locale.diskFull
                FailureKind.FILE_ACCESS_DENIED -> locale.fileAccessDenied
                FailureKind.DOWNLOAD_DAMAGED -> locale.downloadDamaged
            }
        }
        return fill(pair.first) to fill(pair.second)
    }

    /** One line for places that show a single message: the headline, then what to do. */
    fun sentence(language: String, feature: String? = null): String {
        val (title, hint) = text(language, feature)
        return joinSentence(title, hint)
    }

    /** The headline alone, without closing punctuation, to name the cause inside another sentence. */
    fun headline(language: String): String = text(language).first.trimEnd('.', '!', '?')

    /**
     * What a result window or notice shows: a credential headline alone (it
     * already says what to do), otherwise the full sentence.
     */
    fun message(language: String, feature: String? = null): String =
        if (kind.isCredential) text(language, feature).first else sentence(language, feature)

    /** The credential headline is the text shared with the API-key notices on both platforms. */
    private fun credentialText(
        language: String,
        pair: Pair<String, String>,
        fill: (String) -> String,
    ): Pair<String, String> {
        val marker = if (kind == FailureKind.MISSING_KEY) "NO_API_KEY" else "INVALID_API_KEY"
        val code = provider?.let { "$marker:$it" } ?: marker
        return (apiKeyErrorToastText(code, language) ?: fill(pair.first)) to fill(pair.second)
    }

    companion object {
        /** The longest cause text a notice shows; full chains belong in the log. */
        const val DETAIL_LIMIT = 180

        fun fromText(text: String): UserFailure {
            val lower = text.asciiLowercase()
            val kind = kindOfText(lower)
            return UserFailure(
                kind = kind,
                provider = providerOfText(lower),
                detail = oneLine(stripMarkers(text)),
                connectionLost = kind == FailureKind.OFFLINE && droppedConnectionText(lower),
            )
        }

        /**
         * The whole cause chain is read, so a wrapped provider message still
         * decides the kind. Android's network exceptions name no cause in
         * their text, so their type does when the text names none.
         */
        fun fromThrowable(error: Throwable): UserFailure {
            val failure = fromText(causeChainText(error))
            val causes = generateSequence(error) { it.cause }
            val dropped = causes.any(::causeDroppedConnection)
            if (failure.kind != FailureKind.OTHER) {
                return failure.copy(connectionLost = failure.connectionLost || (failure.kind == FailureKind.OFFLINE && dropped))
            }
            return when {
                causes.any { it is SocketTimeoutException } -> failure.copy(kind = FailureKind.TIMEOUT)
                dropped -> failure.copy(kind = FailureKind.OFFLINE, connectionLost = true)
                causes.any { it is UnknownHostException || it is SocketException } -> failure.copy(kind = FailureKind.OFFLINE)
                else -> failure
            }
        }
    }
}

/**
 * An open connection that dropped without the other side saying why (Windows
 * `cause_dropped_connection`): a reset or abort, or a stream that ended early.
 * A connect that never succeeded is not one.
 */
private fun causeDroppedConnection(cause: Throwable): Boolean = when (cause) {
    is java.net.ConnectException, is java.net.NoRouteToHostException -> false
    is EOFException -> true
    is SocketException -> cause.message?.asciiLowercase()?.let(::droppedConnectionText) == true ||
        cause.message?.asciiLowercase()?.contains("socket closed") == true
    else -> false
}

/** Every message in a cause chain, outermost first, as Windows reads `{error:#}`. */
internal fun causeChainText(error: Throwable): String = generateSequence(error) { it.cause }
    .take(8)
    .mapNotNull { it.message ?: it::class.simpleName }
    .distinct()
    .joinToString(": ")

/** A headline and its hint as one line: "Title. Hint". */
internal fun joinSentence(title: String, hint: String): String = when {
    hint.isEmpty() -> title
    title.isEmpty() -> hint
    title.endsWith('.') || title.endsWith('!') || title.endsWith('?') -> "$title $hint"
    else -> "$title. $hint"
}

/** The cause on one line, without internal markers, cut to notice length. */
internal fun oneLine(text: String): String {
    val line = text.split(Regex("\\s+")).filter(String::isNotEmpty).joinToString(" ")
    if (line.length <= UserFailure.DETAIL_LIMIT) return line
    return line.take(UserFailure.DETAIL_LIMIT - 1).trimEnd() + "…"
}

private val INTERNAL_MARKERS = listOf(
    "PROVIDER_RESPONSE_INVALID:",
    "PROVIDER_TRANSPORT_UNAVAILABLE:",
    "EMPTY_MODEL_RESPONSE:",
    "PROVIDER_REQUEST_LIMIT:",
    "MODEL_UNAVAILABLE:",
)

/** Internal routing markers say nothing to the user. */
private fun stripMarkers(text: String): String =
    INTERNAL_MARKERS.fold(text) { current, marker -> current.replace(marker, "") }

/** "in about 5 min": rounded up, so the model is free by the time stated. */
private fun waitText(locale: UserFailureLocale, seconds: Long): String {
    val (template, count) = when {
        seconds <= 0L -> return locale.waitMoment
        seconds < 60L -> locale.waitSeconds to seconds
        seconds < 3_600L -> locale.waitMinutes to (seconds + 59L) / 60L
        else -> locale.waitHours to (seconds + 3_599L) / 3_600L
    }
    return template.replace("{n}", count.toString())
}
