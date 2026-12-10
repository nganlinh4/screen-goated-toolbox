package dev.screengoated.toolbox.mobile.phonecontrol.tools

import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialCheckpoint
import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialDecision
import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialEffect
import dev.screengoated.toolbox.mobile.phonecontrol.capability.CapabilityState
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * `act` and each `do_steps` step. The provider is always asked first without
 * authority, so a routine target acts at once. A consequential refusal names the
 * protected control; only the host [checkpoint] can then turn the model's
 * `confirm` claim into the provider's confirmed dispatch.
 */
internal suspend fun handleAct(
    job: PhoneControlToolJobContext,
    args: JsonObject,
    checkpoint: ConsequentialCheckpoint,
    requestedTool: String = "act",
    backend: AccessibilityToolBackend = AndroidAccessibilityToolBackend,
): PhoneControlToolExecution {
    val id = args.int("id")
        ?: return invalidArgs(
            job,
            requestedTool,
            "$requestedTool requires integer id",
            argumentField = "id",
            contractReason = "missing_or_invalid",
        )
    val verb = parseActionVerb(args.string("verb"))
        ?: return invalidArgs(
            job,
            requestedTool,
            "unknown or missing act verb",
            argumentField = "verb",
            contractReason = "missing_or_invalid",
            rejectedToken = rejectedEnumToken(args.string("verb")),
        )
    val confirmClaim = args.confirmationOrNull()
        ?: return invalidArgs(
            job,
            requestedTool,
            "confirm must be a boolean when provided",
            argumentField = "confirm",
            contractReason = "invalid_type",
        )
    val capability = capabilityForVerb(verb)
    val value = args.string("value")
    val attemptedTarget = attemptedTargetData(id, backend.currentTargetIdentity(id))
    val first = backend.act(id, verb, value, confirmed = false)
    val refused = first as? AccessibilityProviderResult.Failure
    val protectedTarget = refused?.consequentialTarget
        ?: return actOutcome(job, requestedTool, capability, first, backend, attemptedTarget)
    val effect = ConsequentialEffect(protectedTarget, verb.wireName, requestedTool, confirmClaim)
    return when (val decision = checkpoint.admit(job.turnId, effect)) {
        is ConsequentialDecision.Refused -> accessibilityFailure(
            job,
            requestedTool,
            capability,
            refused.copy(code = decision.code, message = decision.message),
            backend,
            attemptedTarget.with(decision.receiptData()),
        )
        is ConsequentialDecision.Admitted -> actOutcome(
            job,
            requestedTool,
            capability,
            backend.act(id, verb, value, confirmed = true),
            backend,
            attemptedTarget.with(buildJsonObject { put("consequential_checkpoint", decision.receipt) }),
        )
    }
}

private fun actOutcome(
    job: PhoneControlToolJobContext,
    requestedTool: String,
    capability: String,
    outcome: AccessibilityProviderResult<AccessibilityActionOutcome>,
    backend: AccessibilityToolBackend,
    structuralData: JsonObject,
): PhoneControlToolExecution = when (outcome) {
    is AccessibilityProviderResult.Failure -> accessibilityFailure(
        job,
        requestedTool,
        capability,
        outcome,
        backend,
        structuralData,
    )
    is AccessibilityProviderResult.Success -> actionSuccess(
        job,
        requestedTool,
        capability,
        outcome.value,
        structuralData,
    )
}

private fun actionSuccess(
    job: PhoneControlToolJobContext,
    requestedTool: String,
    capability: String,
    outcome: AccessibilityActionOutcome,
    structuralData: JsonObject,
): PhoneControlToolExecution = PhoneControlToolExecution(
    response = toolResponse(
        job = job,
        requestedTool = requestedTool,
        capability = capability,
        provider = ACCESSIBILITY_PROVIDER,
        providerState = CapabilityState.READY,
        code = outcome.code,
        observationGeneration = outcome.generation,
        effect = outcome.effect,
        snapshotInvalidated = outcome.snapshotInvalidated,
        freshObservationRequired = outcome.freshObservationRequired,
        data = buildJsonObject {
            structuralData.forEach { (key, value) -> put(key, value) }
            outcome.message?.let { put("message", it) }
        },
    ),
    mutating = outcome.effect != EffectCertainty.PROVEN_NO_EFFECT,
    refreshScreenFrame = outcome.snapshotInvalidated,
)

private fun attemptedTargetData(
    id: Int,
    identity: PhoneControlTargetIdentity?,
): JsonObject = buildJsonObject {
    put("attempted_target_id", id)
    identity?.let { target ->
        put("target_snapshot_generation", target.snapshotGeneration)
        put("target_display_id", target.displayId)
        put("target_window_id", target.windowId)
    }
}

private fun JsonObject.with(extra: JsonObject): JsonObject = JsonObject(this + extra)

private val AccessibilityActionVerb.wireName: String
    get() = name.lowercase()

private fun parseActionVerb(value: String?): AccessibilityActionVerb? = value
    ?.uppercase()
    ?.let { name -> runCatching { AccessibilityActionVerb.valueOf(name) }.getOrNull() }

private const val ACCESSIBILITY_PROVIDER = "accessibility"
