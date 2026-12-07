package dev.screengoated.toolbox.mobile.shared.failure

/*
 * The one place Android reads a failure kind out of error text. A line-by-line
 * port of `kind_of_text`, `http_status` and `provider_of_text` in the Windows
 * `src/user_failure/report.rs`; both platforms replay
 * `parity-fixtures/user-failures/classification.json`, so keep the marker
 * lists and their precedence identical.
 */

/** ASCII-only lowercase, as Rust's `to_ascii_lowercase`, so offsets never shift. */
internal fun String.asciiLowercase(): String =
    buildString(length) { this@asciiLowercase.forEach { append(if (it in 'A'..'Z') it + 32 else it) } }

private fun String.hasAny(markers: List<String>): Boolean = markers.any { it in this }

private val MISSING_KEY_MARKERS = listOf(
    "no_api_key", "api key is not configured", "api key is missing", "missing api key",
)
private val INVALID_KEY_MARKERS = listOf(
    "invalid_api_key", "api key not valid", "api_key_invalid", "api key expired", "api_key_expired",
    "invalid api key", "incorrect api key", "invalid x-api-key", "api key is not valid",
    "api key is invalid", "reported as leaked",
)
private val REGION_MARKERS = listOf(
    "user location is not supported", "not available in your country", "unsupported_country",
    "region is not supported",
)
private val CONTENT_BLOCK_MARKERS = listOf(
    "blocked response", "prohibited_content", "blocklist", "content_filter", "content filter",
    "image_safety", "\"safety\"", "reason: safety", "blockreason", "\"recitation\"", "\"spii\"",
    "was flagged",
)

/** An account balance or spending allowance; every model of the provider shares it. */
internal val ACCOUNT_BALANCE_MARKERS = listOf(
    "insufficient_quota", "payment required", "insufficient credit", "insufficient funds",
    "out of credits", "credit balance is too low", "spending limit",
)
private val QUOTA_MARKERS = listOf(
    "insufficient_quota", "exceeded your current quota", "check your plan and billing",
    "payment required", "insufficient credit", "out of credits", "credit balance is too low",
    "insufficient funds", "resource_exhausted", "quota exceeded", "quota_exceeded", "spending limit",
)
private val INPUT_TOO_LARGE_MARKERS = listOf(
    "provider_request_limit", "request too large", "payload too large", "request entity too large",
    "context_length_exceeded", "maximum context length", "too many tokens", "local byte limit",
    "file too large", "payload size exceeds", "too large for", "request-size budget",
    "reduce the length", "exceeds the maximum number of tokens",
)
private val RATE_LIMIT_MARKERS = listOf(
    "model_rate_limit_cooldown", "rate limit", "rate_limit", "too many requests",
)
private val UNSUPPORTED_MARKERS = listOf(
    "search_unsupported", "search_requires_explicit_opt_in", "search_structured_output_unsupported",
    "structured_output_unsupported",
)
private val MODEL_UNAVAILABLE_MARKERS = listOf(
    "model_unavailable", "model config not found", "model_not_found", "model not found",
    "is not found for api version", "not supported for bidigeneratecontent",
    "not supported for generatecontent", "does not exist", "decommissioned", "try pulling it",
)
private val ACCESS_DENIED_MARKERS = listOf("permission_denied", "permission denied")
private val DISK_FULL_MARKERS = listOf("no space left", "disk full", "not enough space", "os error 112")
private val FILE_ACCESS_MARKERS = listOf(
    "being used by another process", "os error 32", "access is denied", "os error 5)",
)
private val DOWNLOAD_DAMAGED_MARKERS = listOf(
    "pinned digest", "checksum", "download ended at byte", "archive contains an undeclared",
)
private val MICROPHONE_MARKERS = listOf("no input device", "no default input device", "microphone")
private val AUDIO_OUTPUT_MARKERS = listOf("no output device", "no default output device", "no audio output")
private val OFFLINE_MARKERS = listOf(
    "provider_transport_unavailable", "no such host", "host not found", "failed to lookup address",
    "could not resolve", "name or service not known", "network is unreachable", "network unreachable",
    "connection refused", "connection failed", "actively refused", "getaddrinfo failed",
    "os error 10061", "os error 11001", "os error 10051", "os error 10065",
)

/**
 * How a dropped connection reads once it is text: a reset, an abort, a socket
 * already closed, the Live session's words for a close without a frame, and a
 * normal, going-away or abnormal close code whose reason names no other cause.
 * Refusals (1007, 1008, ...) are not among them: retrying cannot clear those.
 */
private val DROPPED_CONNECTION_MARKERS = listOf(
    "connection reset", "connection aborted", "forcibly closed", "connection closed normally",
    "trying to work with closed connection", "without a close frame",
    "(code 1000", "(code 1001", "(code 1006",
    "os error 10053", "os error 10054",
)
/** Whether lowercase text describes a connection that was open and dropped. */
internal fun droppedConnectionText(text: String): Boolean = text.hasAny(DROPPED_CONNECTION_MARKERS)

private val TIMEOUT_MARKERS = listOf(
    "timed out", "timeout", "deadline exceeded", "deadline_exceeded", "os error 10060",
)
private val OUTAGE_MARKERS = listOf(
    "overloaded", "service unavailable", "\"unavailable\"", "internal server error", "internal error",
    "bad gateway", "(code 1011)",
)
private val BAD_RESPONSE_MARKERS = listOf("provider_response_invalid", "empty_model_response")

/** The kind named by lowercase error text, in the Windows precedence order. */
internal fun kindOfText(text: String): FailureKind {
    val status = httpStatus(text)
    return when {
        text.hasAny(MISSING_KEY_MARKERS) -> FailureKind.MISSING_KEY
        text.hasAny(INVALID_KEY_MARKERS) || status == 401 -> FailureKind.INVALID_KEY
        "provider_disabled" in text -> FailureKind.PROVIDER_DISABLED
        text.hasAny(REGION_MARKERS) -> FailureKind.REGION_UNSUPPORTED
        text.hasAny(CONTENT_BLOCK_MARKERS) -> FailureKind.CONTENT_BLOCKED
        text.hasAny(QUOTA_MARKERS) || status == 402 -> FailureKind.QUOTA_EXHAUSTED
        text.hasAny(INPUT_TOO_LARGE_MARKERS) || status == 413 -> FailureKind.INPUT_TOO_LARGE
        text.hasAny(RATE_LIMIT_MARKERS) || status == 429 -> FailureKind.RATE_LIMITED
        text.hasAny(UNSUPPORTED_MARKERS) -> FailureKind.UNSUPPORTED
        text.hasAny(MODEL_UNAVAILABLE_MARKERS) || status == 404 -> FailureKind.MODEL_UNAVAILABLE
        text.hasAny(ACCESS_DENIED_MARKERS) || status == 403 -> FailureKind.ACCESS_DENIED
        text.hasAny(DISK_FULL_MARKERS) -> FailureKind.DISK_FULL
        text.hasAny(FILE_ACCESS_MARKERS) -> FailureKind.FILE_ACCESS_DENIED
        text.hasAny(DOWNLOAD_DAMAGED_MARKERS) -> FailureKind.DOWNLOAD_DAMAGED
        text.hasAny(MICROPHONE_MARKERS) -> FailureKind.MICROPHONE_UNAVAILABLE
        text.hasAny(AUDIO_OUTPUT_MARKERS) -> FailureKind.AUDIO_OUTPUT_UNAVAILABLE
        text.hasAny(OFFLINE_MARKERS) || text.hasAny(DROPPED_CONNECTION_MARKERS) -> FailureKind.OFFLINE
        text.hasAny(TIMEOUT_MARKERS) || status == 408 || status == 504 -> FailureKind.TIMEOUT
        text.hasAny(OUTAGE_MARKERS) || (status != null && status in 500..599) -> FailureKind.PROVIDER_OUTAGE
        text.hasAny(BAD_RESPONSE_MARKERS) -> FailureKind.BAD_RESPONSE
        else -> FailureKind.OTHER
    }
}

private val STATUS_PREFIXES = listOf("http ", "status code ", "status: ", "http error: ")

/**
 * An HTTP status only where lowercase text says it is one, so numbers inside
 * provider messages ("limit: 250") are never taken for a status.
 */
internal fun httpStatus(text: String): Int? = STATUS_PREFIXES.firstNotNullOfOrNull { prefix ->
    var index = text.indexOf(prefix)
    var found: Int? = null
    while (index >= 0 && found == null) {
        val digits = text.substring(index + prefix.length).takeWhile { it in '0'..'9' }
        found = digits.takeIf { it.length == 3 }?.toInt()?.takeIf { it in 400..599 }
        index = text.indexOf(prefix, index + 1)
    }
    found
}

private val PROVIDER_MARKERS = listOf("no_api_key:", "invalid_api_key:", "provider_disabled:")
private val PROVIDER_NEEDLES = listOf(
    "generativelanguage" to "google",
    "gemini" to "google",
    "groq" to "groq",
    "openrouter" to "openrouter",
    "nvidia" to "nvidia",
    "taalas" to "taalas",
    "ollama" to "ollama",
    "openai" to "openai",
    "anthropic" to "anthropic",
)

/**
 * The provider named by lowercase error text, as a catalog key: a key
 * marker's provider (`no_api_key:groq`) first, then a provider's name or host.
 */
internal fun providerOfText(text: String): String? {
    PROVIDER_MARKERS.firstNotNullOfOrNull { marker ->
        text.indexOf(marker).takeIf { it >= 0 }?.let { text.substring(it + marker.length) }
    }?.let { tail ->
        val key = tail.trimStart().takeWhile { it.isAsciiAlphanumeric() || it == '_' || it == '-' }
        if (key.isNotEmpty()) return providerKey(key)
    }
    return PROVIDER_NEEDLES.firstOrNull { (needle, _) -> needle in text }?.second
}

private fun Char.isAsciiAlphanumeric(): Boolean = this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9'

/** The catalog's provider key for a name the code or a marker uses. */
internal fun providerKey(name: String): String = when (val key = name.trim().asciiLowercase()) {
    "gemini", "gemini-live" -> "google"
    else -> key
}

/** The provider's name as the app shows it (Windows `provider_full_name`). */
internal fun providerFullName(provider: String): String = when (provider) {
    "google", "gemini-live" -> "Gemini"
    "google-gtx" -> "Google Translate"
    "edge-tts" -> "Microsoft Edge"
    "groq" -> "Groq"
    "openrouter" -> "OpenRouter"
    "nvidia" -> "NVIDIA"
    "ollama" -> "Ollama"
    "qrserver" -> "QR"
    "taalas" -> "Taalas"
    "openai" -> "OpenAI"
    "anthropic" -> "Anthropic"
    else -> provider
}
