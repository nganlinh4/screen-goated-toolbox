package dev.screengoated.toolbox.mobile.preset

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

/** Names the model that takes over after a failure. */
internal fun interface PresetRetryOrder {
    fun next(current: String, failed: List<String>, blocked: Set<PresetModelProvider>): PresetModelDescriptor?
}

/** Keeps a walk's shared effects from outliving the request that started it. */
internal interface PresetWalkOwner {
    suspend fun ensureActive()

    /** Runs [action] while the request is current, otherwise throws [CancellationException]. */
    fun <T> owned(action: () -> T): T
}

/** A walk that only its own coroutine can end. */
internal object CoroutineWalkOwner : PresetWalkOwner {
    override suspend fun ensureActive() = currentCoroutineContext().ensureActive()

    override fun <T> owned(action: () -> T): T = action()
}

internal data class PresetModelAnswer(val model: PresetModelDescriptor, val text: String)

/**
 * Asks one model after another until one answers. Preset steps, refine and
 * recordings share this loop, so all of them leave a failing or silent model in
 * the same way (Windows `src/overlay/process/chain/model_walk.rs`).
 */
internal class PresetModelWalk(
    private val first: PresetModelDescriptor,
    /** The user's own choice, whose cause is reported first when every model fails. */
    chosenId: String,
    /** Where to go after a failure; without it only [first] is asked. */
    private val order: PresetRetryOrder?,
    private val apiKeys: ApiKeys,
    private val settings: PresetRuntimeSettings,
    private val language: String,
    private val owner: PresetWalkOwner = CoroutineWalkOwner,
) {
    private val attempts = PresetAttemptLog(chosenId)
    private val failedIds = mutableListOf<String>()
    private val blockedProviders = linkedSetOf<PresetModelProvider>()

    /**
     * Throws [PresetStepFailure] with the cause that matters most when no model
     * answers. [isFinal] errors, which no other model can repair, end the walk
     * as they are. An empty answer counts as a failure.
     */
    suspend fun run(
        isFinal: (Throwable) -> Boolean = { false },
        onFallback: (PresetModelDescriptor) -> Unit,
        attempt: suspend (PresetModelDescriptor) -> Result<String>,
    ): PresetModelAnswer {
        var model = first
        while (true) {
            owner.ensureActive()
            val probe = PresetModelAttempt(model.id)
            val skipped = owner.owned { skipReason(model) ?: claimPresetModelAttempt(probe) }
            val error = if (skipped != null) {
                IllegalStateException(skipped)
            } else {
                val result = ask(model, probe, attempt)
                val error = result.exceptionOrNull()
                if (error == null) {
                    ownedProbe(probe) { recordPresetModelSuccess(probe) }
                    return PresetModelAnswer(model, result.getOrThrow())
                }
                if (error is CancellationException || isFinal(error)) {
                    releasePresetModelProbe(probe)
                    throw error
                }
                ownedProbe(probe) { recordPresetModelFailure(probe, error.text()) }
                error
            }
            val next = modelAfter(model, error, wasSkipped = skipped != null)
            onFallback(next)
            model = next
        }
    }

    private fun skipReason(model: PresetModelDescriptor): String? = preflightSkipReason(
        modelId = model.id,
        provider = model.provider,
        apiKeys = apiKeys,
        blockedProviders = blockedProviders,
        settings = settings,
    )

    private suspend fun ask(
        model: PresetModelDescriptor,
        probe: PresetModelAttempt,
        attempt: suspend (PresetModelDescriptor) -> Result<String>,
    ): Result<String> = try {
        val result = attempt(model)
        owner.ensureActive()
        if (result.getOrNull()?.isBlank() == true) {
            Result.failure(IllegalStateException("EMPTY_MODEL_RESPONSE:${model.fullName}"))
        } else {
            result
        }
    } catch (error: Exception) {
        releasePresetModelProbe(probe)
        throw error
    }

    private fun modelAfter(
        model: PresetModelDescriptor,
        error: Throwable,
        wasSkipped: Boolean,
    ): PresetModelDescriptor {
        val worded = presetAttemptFailure(error.text(), model, language)
        attempts.record(model.id, worded)
        // A skipped model sent nothing, so the next one is always worth trying.
        if (!wasSkipped && !shouldAdvanceRetryChain(error.text())) throw PresetStepFailure(worded, error)
        if (shouldBlockRetryProvider(error.text())) blockedProviders += model.provider
        failedIds += model.id
        // Every model was tried: report the cause that matters most.
        return order?.next(model.id, failedIds, blockedProviders)
            ?: throw PresetStepFailure(attempts.reported() ?: worded, error)
    }

    private fun ownedProbe(probe: PresetModelAttempt, action: () -> Unit) = try {
        owner.owned(action)
    } catch (cancelled: CancellationException) {
        releasePresetModelProbe(probe)
        throw cancelled
    }

    private fun Throwable.text(): String = message ?: "Execution failed"
}
