package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.failure.FailureKind

private const val RATE_LIMIT_DEFAULT_MILLIS = 5L * 60L * 1_000L
private const val TIMEOUT_OPEN_MILLIS = 60_000L
private const val UNAVAILABLE_OPEN_MILLIS = 6L * 60L * 60L * 1_000L
private const val BILLING_OPEN_MILLIS = 6L * 60L * 60L * 1_000L
private const val MINIMUM_REPORTED_MILLIS = 5_000L
private const val MAXIMUM_REPORTED_MILLIS = 6L * 60L * 60L * 1_000L
private const val INITIAL_FAILURE_MILLIS = 15_000L

internal enum class PresetCircuitKind(val reason: String, val durationMillis: Long, val failureKind: FailureKind) {
    RATE_LIMIT("MODEL_RATE_LIMIT_COOLDOWN", RATE_LIMIT_DEFAULT_MILLIS, FailureKind.RATE_LIMITED),
    FIRST_TIMEOUT("MODEL_FIRST_TIMEOUT_COOLDOWN", INITIAL_FAILURE_MILLIS, FailureKind.TIMEOUT),
    SECOND_TIMEOUT("MODEL_TIMEOUT_COOLDOWN", INITIAL_FAILURE_MILLIS, FailureKind.TIMEOUT),
    INVALID_RESPONSE("MODEL_INVALID_RESPONSE_COOLDOWN", INITIAL_FAILURE_MILLIS, FailureKind.BAD_RESPONSE),
    TIMEOUT("MODEL_TIMEOUT_COOLDOWN", TIMEOUT_OPEN_MILLIS, FailureKind.TIMEOUT),
    UNAVAILABLE("MODEL_UNAVAILABLE_COOLDOWN", UNAVAILABLE_OPEN_MILLIS, FailureKind.MODEL_UNAVAILABLE),
    BILLING("MODEL_BILLING_COOLDOWN", BILLING_OPEN_MILLIS, FailureKind.QUOTA_EXHAUSTED),
}

private sealed interface PresetCircuitState {
    data object Monitoring : PresetCircuitState
    data class Open(val kind: PresetCircuitKind, val untilMillis: Long) : PresetCircuitState
    data class HalfOpen(val kind: PresetCircuitKind, val owner: PresetModelAttempt?) : PresetCircuitState
}

/** Identity of one provider attempt, including attempts started while the circuit was healthy. */
internal class PresetModelAttempt(val modelId: String)

private val presetCircuitLock = Any()
private val presetCircuits = mutableMapOf<String, PresetCircuitState>()
private fun monotonicMillis(): Long = System.nanoTime() / 1_000_000L

internal fun recordPresetModelFailure(modelId: String, error: String) {
    recordPresetModelFailureAt(modelId, error, monotonicMillis())
}

internal fun recordPresetModelFailure(attempt: PresetModelAttempt, error: String) {
    recordPresetModelFailureAt(attempt.modelId, error, monotonicMillis(), attempt)
}

internal fun recordPresetModelSuccess(modelId: String) {
    synchronized(presetCircuitLock) { presetCircuits.remove(modelId) }
}

internal fun recordPresetModelSuccess(attempt: PresetModelAttempt) {
    synchronized(presetCircuitLock) {
        val state = presetCircuits[attempt.modelId]
        if (state is PresetCircuitState.Open ||
            (state is PresetCircuitState.HalfOpen && state.owner !== attempt)) return
        presetCircuits.remove(attempt.modelId)
    }
}

internal fun releasePresetModelProbe(attempt: PresetModelAttempt) {
    releasePresetModelProbeAt(attempt.modelId, monotonicMillis(), attempt)
}

internal fun releasePresetModelProbeAt(modelId: String, nowMillis: Long, attempt: PresetModelAttempt? = null) {
    synchronized(presetCircuitLock) {
        val state = presetCircuits[modelId]
        if (state is PresetCircuitState.HalfOpen && state.owner === attempt) {
            presetCircuits[modelId] = PresetCircuitState.Open(state.kind, nowMillis)
        }
    }
}

internal fun claimPresetModelAttempt(attempt: PresetModelAttempt): String? =
    claimPresetModelAttemptAt(attempt.modelId, monotonicMillis(), attempt)

internal fun presetModelCircuitSkipReason(modelId: String): String? =
    presetModelCircuitSkipReasonAt(modelId, monotonicMillis())

/**
 * Benches a model by what its failure says about the model's health
 * (Windows `record_model_failure_at`); a failure that says nothing about it
 * (a blocked prompt, a rejected key) leaves the model eligible, and a probe
 * that ended that way passed.
 */
internal fun recordPresetModelFailureAt(modelId: String, error: String, nowMillis: Long, attempt: PresetModelAttempt? = null) {
    val cause = PresetChainFailure.of(error).cooldown()
    // A provider that says when it reopens is more accurate than any constant.
    fun duration(kind: PresetCircuitKind): Long =
        if (kind == PresetCircuitKind.RATE_LIMIT) reportedCooldownMillis(error) ?: kind.durationMillis
        else kind.durationMillis
    synchronized(presetCircuitLock) {
        val current = presetCircuits[modelId]
        if (current is PresetCircuitState.HalfOpen && current.owner !== attempt) return
        if (cause == null) {
            if (current is PresetCircuitState.HalfOpen) presetCircuits.remove(modelId)
            return
        }
        var state = current ?: PresetCircuitState.Monitoring
        if (state is PresetCircuitState.Open) {
            if (state.untilMillis > nowMillis) return
            state = PresetCircuitState.HalfOpen(state.kind, attempt)
        }
        val kind = when (cause) {
            PresetCooldownCause.TIMEOUT -> when ((state as? PresetCircuitState.HalfOpen)?.kind) {
                null -> PresetCircuitKind.FIRST_TIMEOUT
                PresetCircuitKind.FIRST_TIMEOUT -> PresetCircuitKind.SECOND_TIMEOUT
                PresetCircuitKind.SECOND_TIMEOUT, PresetCircuitKind.TIMEOUT -> PresetCircuitKind.TIMEOUT
                else -> PresetCircuitKind.FIRST_TIMEOUT
            }
            PresetCooldownCause.RATE_LIMIT -> PresetCircuitKind.RATE_LIMIT
            PresetCooldownCause.UNAVAILABLE -> PresetCircuitKind.UNAVAILABLE
            PresetCooldownCause.BILLING -> PresetCircuitKind.BILLING
            PresetCooldownCause.INVALID_RESPONSE -> PresetCircuitKind.INVALID_RESPONSE
        }
        presetCircuits[modelId] = PresetCircuitState.Open(kind, nowMillis + duration(kind))
    }
}

internal fun claimPresetModelAttemptAt(modelId: String, nowMillis: Long, attempt: PresetModelAttempt? = null): String? =
    synchronized(presetCircuitLock) {
        when (val state = presetCircuits[modelId]) {
            null, is PresetCircuitState.Monitoring -> null
            is PresetCircuitState.Open -> if (state.untilMillis > nowMillis) {
                circuitReason(state.kind, modelId, state.untilMillis - nowMillis)
            } else {
                presetCircuits[modelId] = PresetCircuitState.HalfOpen(state.kind, attempt)
                null
            }
            is PresetCircuitState.HalfOpen -> "MODEL_COOLDOWN_PROBE_IN_FLIGHT:$modelId"
        }
    }

internal fun presetModelCircuitSkipReasonAt(modelId: String, nowMillis: Long): String? =
    synchronized(presetCircuitLock) {
        when (val state = presetCircuits[modelId]) {
            null, is PresetCircuitState.Monitoring -> null
            is PresetCircuitState.Open -> state.takeIf { it.untilMillis > nowMillis }
                ?.let { circuitReason(it.kind, modelId, it.untilMillis - nowMillis) }
            is PresetCircuitState.HalfOpen -> "MODEL_COOLDOWN_PROBE_IN_FLIGHT:$modelId"
        }
    }

internal fun reportedCooldownMillis(error: String): Long? {
    val lower = error.lowercase()
    val tail = listOf("try again in ", "retry in ", "retry after ", "retry-after: ")
        .firstNotNullOfOrNull { marker -> lower.substringAfter(marker, "").takeIf(String::isNotEmpty) }
        ?: return null
    val seconds = parseDurationSeconds(tail.trim()) ?: return null
    return (seconds * 1_000.0).toLong().coerceIn(
        MINIMUM_REPORTED_MILLIS,
        MAXIMUM_REPORTED_MILLIS,
    )
}

internal fun parseDurationSeconds(text: String): Double? {
    var total = 0.0
    val number = StringBuilder()
    var matched = false
    var index = 0
    while (index < text.length) {
        val character = text[index]
        when {
            character.isDigit() || character == '.' -> number.append(character)
            character in "hms" && number.isNotEmpty() -> {
                val value = number.toString().toDoubleOrNull() ?: return null
                val millis = character == 'm' && text.getOrNull(index + 1) == 's'
                total += when {
                    character == 'h' -> value * 3_600.0
                    character == 'm' && !millis -> value * 60.0
                    character == 'm' -> value / 1_000.0
                    else -> value
                }
                if (millis) index += 1
                number.clear()
                matched = true
            }
            else -> break
        }
        index += 1
    }
    if (number.isNotEmpty() && !matched) {
        total = number.toString().toDoubleOrNull() ?: return null
        matched = true
    }
    return total.takeIf { matched && it > 0.0 }
}

private fun circuitReason(kind: PresetCircuitKind, modelId: String, remainingMillis: Long): String =
    "${kind.reason}:$modelId:${((remainingMillis + 999L) / 1_000L).coerceAtLeast(1L)}s"

internal fun clearPresetModelCircuitsForTest() {
    synchronized(presetCircuitLock) { presetCircuits.clear() }
}
