package dev.screengoated.toolbox.mobile.phonecontrol.tools

import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialCheckpoint
import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialDecision
import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialEffect
import dev.screengoated.toolbox.mobile.phonecontrol.authorization.POINTER_CLICK_VERB
import dev.screengoated.toolbox.mobile.phonecontrol.capability.CapabilityState
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** A pointer outcome after the checkpoint, with the receipt fields its refusal adds. */
internal data class CheckedPointerOutcome(
    val input: PointerInputOutcome,
    val data: JsonObject = JsonObject(emptyMap()),
)

/**
 * Pointer routes have no confirmation field. A tap the provider refused at a
 * consequential control records the same block an unconfirmed `act` would and
 * directs the model to the semantic action after the user's reply.
 */
internal fun ConsequentialCheckpoint.pointerOutcome(
    job: PhoneControlToolJobContext,
    route: String,
    input: PointerInputOutcome,
): CheckedPointerOutcome {
    val target = input.consequentialTarget ?: return CheckedPointerOutcome(input)
    val refusal = refuse(
        job.turnId,
        ConsequentialEffect(target, POINTER_CLICK_VERB, route, confirm = false),
    )
    return CheckedPointerOutcome(
        input.copy(code = refusal.code, message = refusal.message),
        refusal.receiptData(),
    )
}

/** Page script or raw keys refused while a same-turn consequential block is pending. */
internal fun consequentialPendingExecution(
    job: PhoneControlToolJobContext,
    requestedTool: String,
    capability: String,
    provider: String,
    observationGeneration: Long,
    refusal: ConsequentialDecision.Refused,
): PhoneControlToolExecution = PhoneControlToolExecution(
    response = toolResponse(
        job = job,
        requestedTool = requestedTool,
        capability = capability,
        provider = provider,
        providerState = CapabilityState.READY,
        code = refusal.code,
        observationGeneration = observationGeneration,
        effect = EffectCertainty.PROVEN_NO_EFFECT,
        snapshotInvalidated = false,
        retryable = true,
        requiredUserStep = CONFIRM_CONSEQUENTIAL_STEP,
        data = buildJsonObject {
            refusal.receiptData().forEach { (key, value) -> put(key, value) }
            put("message", refusal.message)
        },
    ),
    mutating = false,
)

private const val CONFIRM_CONSEQUENTIAL_STEP = "confirm_consequential_action"
