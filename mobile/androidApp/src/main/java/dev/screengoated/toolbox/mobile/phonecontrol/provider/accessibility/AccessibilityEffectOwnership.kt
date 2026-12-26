package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.effect.currentPhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import java.util.concurrent.atomic.AtomicBoolean

internal class OwnedAccessibilityEffect private constructor(
    private val ownerPresent: Boolean,
    private val lease: PhoneControlEffectOwner.EffectLease?,
) : AutoCloseable {
    private val platformAccepted = AtomicBoolean(false)

    val wasAccepted: Boolean
        get() = platformAccepted.get()

    fun dispatchBoolean(dispatch: () -> Boolean): Boolean? {
        val accepted = if (ownerPresent) lease?.dispatchBooleanIfActive(dispatch) else dispatch()
        if (accepted == true) platformAccepted.set(true)
        return accepted
    }

    fun dispatch(dispatch: () -> Unit): Boolean {
        val dispatched = if (ownerPresent) lease?.dispatchIfActive(dispatch) == true else {
            dispatch()
            true
        }
        if (dispatched) platformAccepted.set(true)
        return dispatched
    }

    override fun close() {
        lease?.close()
    }

    companion object {
        suspend fun begin(): OwnedAccessibilityEffect {
            val owner = currentPhoneControlEffectOwner()
                ?: return OwnedAccessibilityEffect(ownerPresent = false, lease = null)
            return OwnedAccessibilityEffect(ownerPresent = true, lease = owner.beginEffect())
        }
    }
}

internal const val INPUT_HELD_CODE = "input_held"

internal sealed interface GuardedDispatchResult {
    data class Dispatched(val accepted: Boolean) : GuardedDispatchResult
    data object Cancelled : GuardedDispatchResult
    data object Held : GuardedDispatchResult
}

internal fun dispatchAccessibilityActionGuarded(
    ownedEffect: OwnedAccessibilityEffect,
    isInputHeld: () -> Boolean,
    performAction: () -> Boolean,
): GuardedDispatchResult {
    var blockedByHold = false
    val accepted = ownedEffect.dispatchBoolean {
        if (isInputHeld()) {
            blockedByHold = true
            false
        } else {
            performAction()
        }
    } ?: return GuardedDispatchResult.Cancelled
    if (blockedByHold) return GuardedDispatchResult.Held
    return GuardedDispatchResult.Dispatched(accepted)
}

internal fun <T> cancelledBeforeDispatch(): AccessibilityProviderResult<T> =
    AccessibilityProviderResult.Failure(
        code = "operation_cancelled",
        message = "The owned operation was cancelled before Android accepted an effect.",
        retryable = false,
        effect = EffectCertainty.PROVEN_NO_EFFECT,
    )

internal fun <T> inputHeldBeforeDispatch(): AccessibilityProviderResult<T> =
    AccessibilityProviderResult.Failure(
        code = INPUT_HELD_CODE,
        message = "Input is currently held.",
        retryable = true,
        freshObservationRequired = false,
        effect = EffectCertainty.PROVEN_NO_EFFECT,
    )
