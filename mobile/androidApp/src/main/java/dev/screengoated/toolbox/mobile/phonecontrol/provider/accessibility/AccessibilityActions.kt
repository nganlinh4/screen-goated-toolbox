package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import android.accessibilityservice.AccessibilityService
import android.os.Bundle
import android.view.accessibility.AccessibilityNodeInfo
import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog as Log
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

internal suspend fun performAccessibilityAction(
    provider: PhoneControlAccessibilityProvider,
    targetId: Int,
    verb: AccessibilityActionVerb,
    value: String?,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<AccessibilityActionOutcome> {
    val ownedEffect = OwnedAccessibilityEffect.begin()
    var platformSettled = false
    try {
    provider.currentActiveOsOwnedStepFailure()?.let { return it }
    val lease = provider.currentLease(targetId) ?: run {
        Log.d(
            TAG,
            "target_lease_missing target_id=$targetId " +
                "current_generation=${provider.observationGeneration}",
        )
        return stale(provider.observationGeneration)
    }
    val captureGeneration = provider.currentCaptureGeneration()
    val currentGeneration = provider.observationGeneration
    if (captureGeneration != lease.identity.snapshotGeneration ||
        currentGeneration != lease.identity.snapshotGeneration
    ) {
        Log.d(
            TAG,
            "target_generation_mismatch target_id=$targetId " +
                "target_generation=${lease.identity.snapshotGeneration} " +
                "capture_generation=${captureGeneration ?: 0L} " +
                "current_generation=$currentGeneration",
        )
        return stale(provider.observationGeneration)
    }
    provider.validateTargetMutation(lease)?.let { return it }

    val dispatch = provider.onServiceMain(failureEffect = EffectCertainty.UNKNOWN) { service ->
        provider.validateTargetMutation(lease)?.let {
            return@onServiceMain it
        }
        val node = resolveAccessibilityNode(service, lease)
            ?: return@onServiceMain stale(provider.observationGeneration)
        if (!node.matches(lease) || !node.isVisibleToUser || !node.isEnabled) {
            return@onServiceMain stale(provider.observationGeneration)
        }
        val structuralFailure = validateVerb(node, verb, value)
        if (structuralFailure != null) {
            return@onServiceMain AccessibilityProviderResult.Failure(
                code = if (structuralFailure == PASSWORD_FILL_REFUSAL) "password_field_blocked" else "invalid_action",
                message = structuralFailure,
                retryable = false,
            )
        }
        val before = ActionPostcondition(
            text = node.text?.toString(),
            checked = node.checkedBoolean().takeIf { node.isCheckable },
            selected = node.isSelected,
        )
        val dispatch = dispatchAccessibilityActionGuarded(ownedEffect, isInputHeld) {
            when (verb) {
                AccessibilityActionVerb.CLICK,
                AccessibilityActionVerb.ACTIVATE,
                AccessibilityActionVerb.SUBMIT,
                AccessibilityActionVerb.TOGGLE,
                -> node.performAction(AccessibilityNodeInfo.ACTION_CLICK)
                AccessibilityActionVerb.FILL -> node.performAction(
                    AccessibilityNodeInfo.ACTION_SET_TEXT,
                    Bundle().apply {
                        putCharSequence(
                            AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,
                            requireNotNull(value),
                        )
                    },
                )
                AccessibilityActionVerb.SELECT ->
                    node.performAction(AccessibilityNodeInfo.ACTION_SELECT)
            }
        }
        val dispatched = when (dispatch) {
            GuardedDispatchResult.Cancelled -> return@onServiceMain cancelledBeforeDispatch()
            GuardedDispatchResult.Held -> return@onServiceMain inputHeldBeforeDispatch()
            is GuardedDispatchResult.Dispatched -> dispatch.accepted
        }
        AccessibilityProviderResult.Success(ActionDispatch(dispatched, before))
    }
    val dispatched = when (dispatch) {
        is AccessibilityProviderResult.Failure -> return dispatch
        is AccessibilityProviderResult.Success -> dispatch.value
    }
    if (!dispatched.dispatched) {
        return AccessibilityProviderResult.Success(
            AccessibilityActionOutcome(
                code = "action_rejected",
                generation = provider.observationGeneration,
                effect = EffectCertainty.PROVEN_NO_EFFECT,
                snapshotInvalidated = false,
                freshObservationRequired = false,
            ),
        )
    }

    provider.invalidate("accessibility_action:$verb")
    val verified = withContext(NonCancellable) {
        delay(POSTCONDITION_DELAY_MS)
        provider.onServiceMain(failureEffect = EffectCertainty.MAY_HAVE_OCCURRED) { service ->
            val resolution = resolveAccessibilityNodePath(service, lease)
            if (resolution.platformReadFailed) {
                return@onServiceMain AccessibilityProviderResult.Failure(
                    code = "postcondition_unavailable",
                    message = "The dispatched action's target could not be read safely.",
                    retryable = true,
                    freshObservationRequired = true,
                    effect = EffectCertainty.MAY_HAVE_OCCURRED,
                )
            }
            AccessibilityProviderResult.Success(
                resolution.node?.takeIf { node -> node.matchesStableIdentity(lease) }?.let { node ->
                    verifyPostcondition(node, verb, value, dispatched.before)
                } == true,
            )
        }
    }
    platformSettled = true
    val postconditionVerified = when (verified) {
        is AccessibilityProviderResult.Failure -> {
            return verified.copy(
                code = "postcondition_unavailable",
                message = "The action was dispatched, but its postcondition could not be read.",
                retryable = true,
                freshObservationRequired = true,
                effect = EffectCertainty.MAY_HAVE_OCCURRED,
            )
        }
        is AccessibilityProviderResult.Success -> verified.value
    }
    val postconditionCode = accessibilityActionPostconditionCode(
        verb,
        postconditionVerified,
    )
    return AccessibilityProviderResult.Success(
        AccessibilityActionOutcome(
            code = postconditionCode,
            generation = provider.observationGeneration,
            effect = if (postconditionVerified) {
                EffectCertainty.VERIFIED
            } else {
                EffectCertainty.MAY_HAVE_OCCURRED
            },
            snapshotInvalidated = true,
            freshObservationRequired = true,
            message = if (postconditionCode == "postcondition_not_verified") {
                "The action was dispatched, but the required state change was not verified."
            } else {
                null
            },
        ),
    )
    } finally {
        try {
            if (ownedEffect.wasAccepted && !platformSettled) {
                withContext(NonCancellable) { delay(POSTCONDITION_DELAY_MS) }
            }
        } finally {
            ownedEffect.close()
        }
    }
}

internal suspend fun performAccessibilityGlobalAction(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilitySurfaceLease,
    action: Int,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<AccessibilityGestureOutcome> {
    val ownedEffect = OwnedAccessibilityEffect.begin()
    var platformSettled = false
    try {
        if (action !in SUPPORTED_GLOBAL_ACTIONS) {
            return invalidGesture(provider.observationGeneration, "Global action is not in the reviewed set.")
        }
        val result = provider.onServiceMain(failureEffect = EffectCertainty.UNKNOWN) { service ->
            provider.validateSurfaceMutation(
                lease,
                affectedBounds = null,
            )?.let { return@onServiceMain it }
            val accepted = when (
                val dispatch = dispatchAccessibilityActionGuarded(ownedEffect, isInputHeld) {
                    service.performGlobalAction(action)
                }
            ) {
                GuardedDispatchResult.Cancelled -> return@onServiceMain cancelledBeforeDispatch()
                GuardedDispatchResult.Held -> return@onServiceMain inputHeldBeforeDispatch()
                is GuardedDispatchResult.Dispatched -> dispatch.accepted
            }
            AccessibilityProviderResult.Success(accepted)
        }
        val dispatched = (result as? AccessibilityProviderResult.Success)?.value
            ?: return result as AccessibilityProviderResult.Failure
        if (!dispatched) {
            return AccessibilityProviderResult.Success(
                AccessibilityGestureOutcome(
                    code = "action_rejected",
                    generation = provider.observationGeneration,
                    effect = EffectCertainty.PROVEN_NO_EFFECT,
                    snapshotInvalidated = false,
                ),
            )
        }
        provider.invalidate("global_action:$action")
        withContext(NonCancellable) { delay(POSTCONDITION_DELAY_MS) }
        platformSettled = true
        return AccessibilityProviderResult.Success(
            AccessibilityGestureOutcome(
                code = "ok",
                generation = provider.observationGeneration,
                effect = EffectCertainty.MAY_HAVE_OCCURRED,
                snapshotInvalidated = true,
            ),
        )
    } finally {
        try {
            if (ownedEffect.wasAccepted && !platformSettled) {
                withContext(NonCancellable) { delay(POSTCONDITION_DELAY_MS) }
            }
        } finally {
            ownedEffect.close()
        }
    }
}

private fun validateVerb(
    node: AccessibilityNodeInfo,
    verb: AccessibilityActionVerb,
    value: String?,
): String? = when (verb) {
    AccessibilityActionVerb.FILL -> when {
        value == null -> "fill requires a value"
        node.isPassword -> PASSWORD_FILL_REFUSAL
        !node.isEditable && !node.supportsAction(AccessibilityNodeInfo.ACTION_SET_TEXT) ->
            "target does not support text editing"
        else -> null
    }
    AccessibilityActionVerb.TOGGLE -> if (node.isCheckable) null else "target is not checkable"
    AccessibilityActionVerb.SELECT -> if (
        node.supportsAction(AccessibilityNodeInfo.ACTION_SELECT)
    ) null else "target does not support selection"
    AccessibilityActionVerb.CLICK,
    AccessibilityActionVerb.ACTIVATE,
    AccessibilityActionVerb.SUBMIT,
    -> if (node.isClickable || node.supportsAction(AccessibilityNodeInfo.ACTION_CLICK)) {
        null
    } else {
        "target does not support activation"
    }
}

private fun verifyPostcondition(
    node: AccessibilityNodeInfo,
    verb: AccessibilityActionVerb,
    value: String?,
    before: ActionPostcondition,
): Boolean = when (verb) {
    AccessibilityActionVerb.FILL -> node.text?.toString() == value
    AccessibilityActionVerb.TOGGLE ->
        before.checked != null && node.checkedBoolean() != before.checked
    AccessibilityActionVerb.SELECT -> node.isSelected && !before.selected
    AccessibilityActionVerb.CLICK,
    AccessibilityActionVerb.ACTIVATE,
    AccessibilityActionVerb.SUBMIT,
    -> false
}

internal fun accessibilityActionPostconditionCode(
    verb: AccessibilityActionVerb,
    verified: Boolean,
): String = if (!verified && verb.requiresVerifiedPostcondition()) {
    "postcondition_not_verified"
} else {
    "ok"
}

private fun AccessibilityActionVerb.requiresVerifiedPostcondition(): Boolean = when (this) {
    AccessibilityActionVerb.FILL,
    AccessibilityActionVerb.SELECT,
    AccessibilityActionVerb.TOGGLE,
    -> true
    AccessibilityActionVerb.CLICK,
    AccessibilityActionVerb.ACTIVATE,
    AccessibilityActionVerb.SUBMIT,
    -> false
}

private fun stale(generation: Long): AccessibilityProviderResult.Failure =
    AccessibilityProviderResult.Failure(
        code = "stale_target",
        message = "The target does not belong to the current observation.",
        retryable = true,
        freshObservationRequired = true,
    )

private data class ActionPostcondition(
    val text: String?,
    val checked: Boolean?,
    val selected: Boolean,
)

private data class ActionDispatch(
    val dispatched: Boolean,
    val before: ActionPostcondition,
)


private val SUPPORTED_GLOBAL_ACTIONS = setOf(
    AccessibilityService.GLOBAL_ACTION_BACK,
    AccessibilityService.GLOBAL_ACTION_HOME,
    AccessibilityService.GLOBAL_ACTION_RECENTS,
    AccessibilityService.GLOBAL_ACTION_NOTIFICATIONS,
    AccessibilityService.GLOBAL_ACTION_QUICK_SETTINGS,
)

private const val POSTCONDITION_DELAY_MS = 120L
private const val PASSWORD_FILL_REFUSAL = "Cannot enter text into a password field."
private const val TAG = "SGTPhoneControlAccessibility"
