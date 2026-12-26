package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.effect.currentPhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.INPUT_HELD_CODE
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

internal fun inputHeldActionOutcome(): ActionOutcome = ActionOutcome(
    ok = false,
    code = INPUT_HELD_CODE,
    message = "Input is currently held.",
    verified = false,
    certainty = HandsEffectCertainty.PROVEN_NO_EFFECT,
)

internal fun inputHeldJson(): JsonObject = buildJsonObject {
    put("ok", false)
    put("code", INPUT_HELD_CODE)
    put("error", "Input is currently held.")
}

/**
 * Atomically gates a synchronous direct platform mutation against [owner] and
 * [isInputHeld] right at the dispatch line. When [owner] is null (unowned
 * legacy caller), checks hold and runs [block] directly; when cancellation wins,
 * returns [cancelled] without invoking [block]; when held wins, returns [held]
 * without marking the effect as possibly occurred.
 */
internal fun <T> dispatchWithEffectOwner(
    owner: PhoneControlEffectOwner?,
    cancelled: () -> T,
    isInputHeld: () -> Boolean = { false },
    held: () -> T = cancelled,
    block: () -> T,
): T {
    if (owner == null) return if (isInputHeld()) held() else block()
    val lease = owner.beginEffect() ?: return cancelled()
    return try {
        var holder: () -> T = cancelled
        var wasHeld = false
        val dispatched = lease.dispatchBooleanIfActive {
            if (isInputHeld()) {
                wasHeld = true
                false
            } else {
                val produced = block()
                holder = { produced }
                true
            }
        }
        when {
            wasHeld -> held()
            dispatched == true -> holder()
            else -> cancelled()
        }
    } finally {
        lease.close()
    }
}

/**
 * Atomically reserves an effect lease for a suspending direct platform mutation
 * (such as CDP calls), falling back to the coroutine-context owner when [owner]
 * is null.
 */
internal suspend fun <T> dispatchSuspendWithEffectOwner(
    owner: PhoneControlEffectOwner?,
    cancelled: () -> T,
    isInputHeld: () -> Boolean = { false },
    held: () -> T = cancelled,
    block: suspend () -> T,
): T {
    val activeOwner = owner ?: currentPhoneControlEffectOwner()
        ?: return if (isInputHeld()) held() else block()
    val lease = activeOwner.beginEffect() ?: return cancelled()
    return try {
        when {
            isInputHeld() -> held()
            !lease.tryReserveDispatch(effectMayChangeUserState = true) -> cancelled()
            else -> block()
        }
    } finally {
        lease.close()
    }
}
