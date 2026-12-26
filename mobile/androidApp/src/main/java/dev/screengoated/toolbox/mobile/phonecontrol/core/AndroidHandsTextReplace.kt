package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTextOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTextTarget
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity

internal suspend fun executeAndroidTextEntry(
    text: String,
    replace: Boolean,
    expectedSurface: AndroidSurfaceIdentity?,
    expectedTarget: PhoneControlTargetIdentity?,
    focusedTextTarget: suspend (AndroidSurfaceIdentity?) -> AccessibilityProviderResult<AccessibilityTextTarget>,
    fillTarget: suspend (Int, String) -> AccessibilityProviderResult<AccessibilityActionOutcome>,
    typeTextTarget: suspend (AccessibilityTextTarget, String, Boolean) -> AccessibilityProviderResult<AccessibilityTextOutcome>,
    isCancelled: suspend () -> Boolean,
    isInputHeld: () -> Boolean = { false },
): ActionOutcome {
    val target = when (val focused = focusedTextTarget(expectedSurface)) {
        is AccessibilityProviderResult.Success -> focused.value
        is AccessibilityProviderResult.Failure -> return focused.toActionOutcome()
    }
    if (target.isProtected) {
        return ActionOutcome(false, "password_field_blocked", "Cannot enter text into a password field.")
    }
    if (expectedTarget != null && !matchesExpectedTargetIdentity(expectedTarget, target.identity)) {
        return ActionOutcome(false, "focus_not_on_target", "Focused editor changed before text dispatch.")
    }
    if (replace) {
        if (isCancelled()) {
            return ActionOutcome(false, "operation_cancelled", "The owned operation was cancelled before text dispatch.")
        }
        if (isInputHeld()) return inputHeldActionOutcome()
        when (val fill = fillTarget(target.id, text)) {
            is AccessibilityProviderResult.Success -> {
                if (fill.value.code == "ok") {
                    return actionOutcomeOf("ok", fill.value.message, fill.value.effect)
                }
                val certainty = mapAccessibilityCertainty(fill.value.code, fill.value.effect)
                if (fill.value.code != "action_rejected" || certainty != HandsEffectCertainty.PROVEN_NO_EFFECT) {
                    return actionOutcomeOf(fill.value.code, fill.value.message, fill.value.effect)
                }
            }
            is AccessibilityProviderResult.Failure -> return fill.toActionOutcome()
        }
    }
    if (isCancelled()) {
        return ActionOutcome(false, "operation_cancelled", "The owned operation was cancelled before text dispatch.")
    }
    if (isInputHeld()) return inputHeldActionOutcome()
    return when (val typed = typeTextTarget(target, text, replace)) {
        is AccessibilityProviderResult.Success -> actionOutcomeOf(
            typed.value.code,
            typed.value.message,
            typed.value.effect,
        )
        is AccessibilityProviderResult.Failure -> typed.toActionOutcome()
    }
}

internal fun actionOutcomeOf(code: String, message: String?, effect: EffectCertainty): ActionOutcome =
    ActionOutcome(
        ok = code == "ok",
        code = code,
        message = message,
        verified = effect == EffectCertainty.VERIFIED,
        certainty = mapAccessibilityCertainty(code, effect),
    )

internal fun AccessibilityProviderResult.Failure.toActionOutcome(): ActionOutcome =
    ActionOutcome(
        ok = false,
        code = code,
        message = message,
        verified = false,
        certainty = mapAccessibilityCertainty(code, effect),
    )
