package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import android.os.Bundle
import android.view.accessibility.AccessibilityNodeInfo
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

internal suspend fun setTextOnFreshNode(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilityTargetLease,
    text: String,
    replaceAll: Boolean,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<AccessibilityTextOutcome> {
    val ownedEffect = OwnedAccessibilityEffect.begin()
    var platformSettled = false
    try {
        val dispatch = provider.onServiceMain(failureEffect = EffectCertainty.UNKNOWN) { service ->
            provider.validateTargetMutation(lease)?.let { return@onServiceMain it }
            val node = resolveExactFocusedEditor(service, lease)
                ?: return@onServiceMain staleTextTarget()
            if (node.isPassword) {
                return@onServiceMain passwordFieldBlocked()
            }
            if (!node.supportsAction(AccessibilityNodeInfo.ACTION_SET_TEXT)) {
                return@onServiceMain exactSetTextUnavailable()
            }
            val before = node.text?.toString() ?: if (
                node.textSelectionStart == 0 && node.textSelectionEnd == 0
            ) {
                ""
            } else {
                return@onServiceMain exactSetTextUnavailable()
            }
            val start = node.textSelectionStart
            val end = node.textSelectionEnd
            val expected = expectedAfterReplacement(before, text, start, end, replaceAll)
                ?: return@onServiceMain exactSetTextUnavailable()
            var blockedByHold = false
            val accepted = ownedEffect.dispatchBoolean {
                if (isInputHeld()) {
                    blockedByHold = true
                    false
                } else {
                    node.performAction(
                        AccessibilityNodeInfo.ACTION_SET_TEXT,
                        Bundle().apply {
                            putCharSequence(
                                AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,
                                expected,
                            )
                        },
                    )
                }
            } ?: return@onServiceMain cancelledBeforeDispatch()
            if (blockedByHold) return@onServiceMain inputHeldBeforeDispatch()
            AccessibilityProviderResult.Success(NodeTextDispatch(accepted, expected))
        }
        val accepted = when (dispatch) {
            is AccessibilityProviderResult.Failure -> return dispatch
            is AccessibilityProviderResult.Success -> dispatch.value
        }
        if (!accepted.accepted) {
            return AccessibilityProviderResult.Success(
                AccessibilityTextOutcome(
                    code = "action_rejected",
                    provider = ACCESSIBILITY_PROVIDER,
                    generation = provider.observationGeneration,
                    effect = EffectCertainty.PROVEN_NO_EFFECT,
                    snapshotInvalidated = false,
                    freshObservationRequired = false,
                ),
            )
        }
        provider.invalidate("accessibility_set_text")
        val verified = withContext(NonCancellable) {
            delay(TEXT_POSTCONDITION_DELAY_MS)
            provider.onServiceMain { service ->
                val node = resolveStableFocusedEditor(service, lease)
                AccessibilityProviderResult.Success(node?.text?.toString() == accepted.expected)
            }
        }
        platformSettled = true
        val isVerified = (verified as? AccessibilityProviderResult.Success)?.value == true
        val outcomeCode = textEditOutcomeCode(replaceAll = replaceAll, verified = isVerified)
        return AccessibilityProviderResult.Success(
            AccessibilityTextOutcome(
                code = outcomeCode,
                provider = ACCESSIBILITY_PROVIDER,
                generation = provider.observationGeneration,
                effect = if (isVerified) EffectCertainty.VERIFIED else EffectCertainty.MAY_HAVE_OCCURRED,
                snapshotInvalidated = true,
                freshObservationRequired = true,
                insertedCodePoints = text.codePointCount(0, text.length),
                message = if (outcomeCode == REPLACEMENT_NOT_VERIFIED_CODE) {
                    "Replacement was committed, but the field did not match the requested text."
                } else {
                    null
                },
            ),
        )
    } finally {
        try {
            if (ownedEffect.wasAccepted && !platformSettled) {
                withContext(NonCancellable) { delay(TEXT_POSTCONDITION_DELAY_MS) }
            }
        } finally {
            ownedEffect.close()
        }
    }
}

private data class NodeTextDispatch(val accepted: Boolean, val expected: String)
