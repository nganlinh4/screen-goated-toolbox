package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.failure.ACCOUNT_BALANCE_MARKERS
import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.failure.UserFailure
import dev.screengoated.toolbox.mobile.shared.failure.asciiLowercase
import dev.screengoated.toolbox.mobile.shared.failure.httpStatus
import dev.screengoated.toolbox.mobile.shared.failure.kindOfText

/** How long the circuit breaker benches a model after a failure. */
internal enum class PresetCooldownCause { RATE_LIMIT, TIMEOUT, UNAVAILABLE, BILLING, INVALID_RESPONSE }

/**
 * What the retry chain does with one failed attempt: try another model, pass
 * over the provider's other models, or bench the model for a while. Port of
 * the Windows `ChainFailure` (`src/retry_model_chain/failure_policy.rs`);
 * every decision starts from the shared [FailureKind], so the notice the user
 * sees and the fallback the chain takes always agree.
 */
internal class PresetChainFailure private constructor(
    val kind: FailureKind,
    /** The whole error in lowercase, for the few facts a kind leaves open. */
    val text: String,
) {
    /**
     * Whether another model can succeed where this one failed. A blocked
     * prompt is not resent elsewhere, and a failure on this device follows
     * the request to every model.
     */
    val advancesChain: Boolean
        get() = when (kind) {
            FailureKind.CONTENT_BLOCKED,
            FailureKind.MICROPHONE_UNAVAILABLE,
            FailureKind.AUDIO_OUTPUT_UNAVAILABLE,
            FailureKind.DISK_FULL,
            FailureKind.FILE_ACCESS_DENIED,
            FailureKind.DOWNLOAD_DAMAGED,
            -> false
            FailureKind.OTHER -> otherIsModelScoped()
            else -> true
        }

    /**
     * Whether every model of the provider fails this request the same way:
     * its key, its switch in Settings, its account balance, the region, or a
     * connection that never reached it. A model-level refusal (403 on one
     * model, a per-model quota) leaves its siblings eligible.
     */
    val blocksProvider: Boolean
        get() = when (kind) {
            FailureKind.MISSING_KEY,
            FailureKind.INVALID_KEY,
            FailureKind.PROVIDER_DISABLED,
            FailureKind.REGION_UNSUPPORTED,
            FailureKind.OFFLINE,
            -> true
            FailureKind.QUOTA_EXHAUSTED -> accountWideQuota()
            else -> "structured_output_rejected" in text
        }

    /**
     * Whether waiting alone can clear it: a per-minute quota window reopens,
     * a used-up balance or a zero allowance never does.
     */
    val reopensByItself: Boolean
        get() = when (kind) {
            FailureKind.QUOTA_EXHAUSTED -> !accountWideQuota() && !zeroAllowance()
            else -> kind.isTransient
        }

    fun cooldown(): PresetCooldownCause? = when (kind) {
        FailureKind.RATE_LIMITED -> PresetCooldownCause.RATE_LIMIT
        FailureKind.QUOTA_EXHAUSTED ->
            if (accountWideQuota() || zeroAllowance()) PresetCooldownCause.BILLING else PresetCooldownCause.RATE_LIMIT
        FailureKind.TIMEOUT -> PresetCooldownCause.TIMEOUT
        FailureKind.OFFLINE -> PresetCooldownCause.TIMEOUT.takeIf { has("timeout", "timed out") }
        // A 404 about something other than the model (a file, a route) says nothing about the model.
        FailureKind.MODEL_UNAVAILABLE -> PresetCooldownCause.UNAVAILABLE.takeIf { has("model", "deployment") }
        FailureKind.PROVIDER_OUTAGE -> PresetCooldownCause.INVALID_RESPONSE
        // A reply cut at the output limit is the request's size, not the model's health.
        FailureKind.BAD_RESPONSE ->
            PresetCooldownCause.INVALID_RESPONSE.takeUnless { "completion token limit" in text }
        else -> null
    }

    private fun has(vararg markers: String): Boolean = markers.any { it in text }

    /** The account's balance or spending allowance, shared by every model. */
    private fun accountWideQuota(): Boolean =
        httpStatus(text) == 402 || ACCOUNT_BALANCE_MARKERS.any { it in text }

    /** A plan with no allowance at all for this model ("limit: 0"). */
    private fun zeroAllowance(): Boolean {
        var index = text.indexOf(ZERO_LIMIT)
        while (index >= 0) {
            val next = text.getOrNull(index + ZERO_LIMIT.length)
            if (next == null || !(next.isDigit() || next == '.')) return true
            index = text.indexOf(ZERO_LIMIT, index + 1)
        }
        return false
    }

    /** An unclassified failure another model may avoid: a rejected request shape, a dropped stream. */
    private fun otherIsModelScoped(): Boolean {
        val status = httpStatus(text)
        if (status != null && (status in MODEL_SCOPED_STATUSES || status >= 500)) return true
        return MODEL_SCOPED_MARKERS.any { it in text }
    }

    companion object {
        fun of(error: String): PresetChainFailure {
            val lower = error.asciiLowercase()
            return PresetChainFailure(kindOfText(lower), lower)
        }

        private const val ZERO_LIMIT = "limit: 0"
        private val MODEL_SCOPED_STATUSES = setOf(400, 409, 422, 425)
        private val MODEL_SCOPED_MARKERS = listOf(
            "peer disconnected", "connection reset", "connection aborted", "connection closed",
            "broken pipe", "not found", "unsupported", "not support",
        )
    }
}

/**
 * The failure a preset error stands for, in the user's terms (Windows
 * `skip_failure`, then the shared classifier). A benched model reports the
 * cause that benched it and, while that cause clears by itself, when it is free.
 */
internal fun presetUserFailure(error: String): UserFailure {
    // "<marker>:<model id>:<seconds>s"; a model id may itself contain ':'.
    val marker = error.substringBefore(':')
    val wait = error.substringAfterLast(':', "").removeSuffix("s").toLongOrNull()
    val benched: Pair<FailureKind, Long?>? = when (marker) {
        "MODEL_TOKEN_BUDGET" -> FailureKind.RATE_LIMITED to wait
        "MODEL_COOLDOWN_PROBE_IN_FLIGHT" -> FailureKind.BAD_RESPONSE to 0L
        else -> PresetCircuitKind.entries.firstOrNull { it.reason == marker }?.failureKind
            ?.let { kind -> kind to wait?.takeIf { kind.isTransient } }
    }
    return benched?.let { (kind, retryAfter) -> UserFailure(kind, retryAfterSeconds = retryAfter, detail = error) }
        ?: UserFailure.fromText(error)
}

/** What a result window or notice shows for a failed preset block. */
internal fun presetFailureMessage(error: String, language: String, feature: String?): String =
    presetUserFailure(error).message(language, feature)
