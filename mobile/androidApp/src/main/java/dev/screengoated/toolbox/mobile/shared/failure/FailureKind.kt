package dev.screengoated.toolbox.mobile.shared.failure

/**
 * The cause of a failure, as the user needs to understand it. Mirrors the
 * Windows `FailureKind` (`src/user_failure/report.rs`); [code] is the stable
 * name shared with Windows, the recorder frontend, logs and
 * `parity-fixtures/user-failures/classification.json`.
 */
internal enum class FailureKind(val code: String) {
    MISSING_KEY("missing_key"),
    INVALID_KEY("invalid_key"),

    /** The plan's request or spending allowance is used up. */
    QUOTA_EXHAUSTED("quota_exhausted"),

    /** A short burst limit; retrying shortly helps. */
    RATE_LIMITED("rate_limited"),
    MODEL_UNAVAILABLE("model_unavailable"),

    /** The chosen model can't do what the step asks (web search, structured output). */
    UNSUPPORTED("unsupported"),

    /** The user turned the provider off in Settings. */
    PROVIDER_DISABLED("provider_disabled"),
    REGION_UNSUPPORTED("region_unsupported"),
    INPUT_TOO_LARGE("input_too_large"),
    CONTENT_BLOCKED("content_blocked"),
    OFFLINE("offline"),
    TIMEOUT("timeout"),
    PROVIDER_OUTAGE("provider_outage"),

    /** The model answered, but with nothing usable (empty, cut off, malformed). */
    BAD_RESPONSE("bad_response"),
    ACCESS_DENIED("access_denied"),
    MICROPHONE_UNAVAILABLE("microphone_unavailable"),
    AUDIO_OUTPUT_UNAVAILABLE("audio_output_unavailable"),
    DISK_FULL("disk_full"),
    FILE_ACCESS_DENIED("file_access_denied"),
    DOWNLOAD_DAMAGED("download_damaged"),
    OTHER("other"),
    ;

    /**
     * Whether the same request can succeed by itself if retried soon.
     * Everything else needs the user to change something first.
     */
    val isTransient: Boolean
        get() = when (this) {
            RATE_LIMITED, OFFLINE, TIMEOUT, PROVIDER_OUTAGE, BAD_RESPONSE, OTHER -> true
            else -> false
        }

    /**
     * How much a cause tells the user, to pick one cause among several
     * attempts: something only they can fix, then a passing condition, then
     * an unclassified error.
     */
    val actionability: Int
        get() = when {
            this == OTHER -> 1
            isTransient -> 2
            else -> 3
        }

    val isCredential: Boolean
        get() = this == MISSING_KEY || this == INVALID_KEY
}
