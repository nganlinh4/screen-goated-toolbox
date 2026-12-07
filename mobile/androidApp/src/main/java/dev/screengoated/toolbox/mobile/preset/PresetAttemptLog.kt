package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.failure.UserFailure
import dev.screengoated.toolbox.mobile.shared.failure.mostActionable

/**
 * Every failed attempt of one chain step, so the step reports the cause that
 * matters instead of whatever the last fallback happened to meet. Port of the
 * Windows `AttemptLog` (`src/overlay/process/chain/attempt_log.rs`).
 */
internal class PresetAttemptLog(private val chosenModelId: String) {
    private val attempts = mutableListOf<Pair<String, UserFailure>>()

    fun record(modelId: String, failure: UserFailure) {
        attempts += modelId to failure
    }

    /**
     * The cause to report once no model is left to try: the chosen model's
     * own cause when it tells the user something, otherwise the most
     * actionable cause any attempt met (a key or quota over a timeout).
     */
    fun reported(): UserFailure? =
        attempts.firstOrNull { (modelId, _) -> modelId == chosenModelId }?.second
            ?.takeIf { it.kind != FailureKind.OTHER }
            ?: mostActionable(attempts.map { it.second })
}

/**
 * A chain step that produced no value: the cause worded for the user, over
 * the error that ended the step (kept as [cause] for logs).
 */
internal class PresetStepFailure(
    val failure: UserFailure,
    cause: Throwable,
) : Exception(cause.message, cause)

/** The user failure a preset step error stands for, keeping a step's chosen cause. */
internal fun presetUserFailure(error: Throwable): UserFailure =
    (error as? PresetStepFailure)?.failure ?: presetUserFailure(error.message ?: error.toString())

/** One attempt's cause, attributed to the model that met it (Windows `StepFailure::new`). */
internal fun presetAttemptFailure(error: String, model: PresetModelDescriptor, language: String): UserFailure =
    presetUserFailure(error).at(providerKey(model.provider), model.localizedName(language).ifBlank { model.fullName })
