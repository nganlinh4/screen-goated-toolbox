package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty

internal enum class FullSelectionStatus {
    ALREADY_FULL,
    ESTABLISHED_BY_ACTION,
    UNREADABLE_TEXT,
    SELECTION_NOT_ESTABLISHED,
    ACCEPTED_UNVERIFIED,
    CANCELLED,
    HELD,
}

internal fun insertAtSelection(text: String, start: Int, end: Int, inserted: String): String {
    val low = minOf(start, end)
    val high = maxOf(start, end)
    return text.substring(0, low) + inserted + text.substring(high)
}

internal fun canFallbackReplaceWithSelection(
    beforeText: String?,
    selectionStart: Int,
    selectionEnd: Int,
): Boolean {
    val before = beforeText ?: return false
    if (before.isEmpty()) {
        return (selectionStart == 0 && selectionEnd == 0) ||
            (selectionStart == -1 && selectionEnd == -1)
    }
    if (selectionStart !in 0..before.length || selectionEnd !in 0..before.length) return false
    return minOf(selectionStart, selectionEnd) == 0 &&
        maxOf(selectionStart, selectionEnd) == before.length
}

internal fun expectedAfterReplacement(
    beforeText: String?,
    replacement: String,
    selectionStart: Int,
    selectionEnd: Int,
    replaceAll: Boolean,
): String? {
    if (replaceAll) return replacement
    val before = beforeText ?: return null
    if (selectionStart !in 0..before.length || selectionEnd !in 0..before.length) return null
    return insertAtSelection(before, selectionStart, selectionEnd, replacement)
}

internal fun textEditOutcomeCode(replaceAll: Boolean, verified: Boolean): String =
    if (replaceAll && !verified) REPLACEMENT_NOT_VERIFIED_CODE else "ok"

internal fun establishFullSelection(
    beforeText: String?,
    selectionStart: Int,
    selectionEnd: Int,
    supportsSetSelection: Boolean,
    applySetSelection: (start: Int, end: Int) -> Boolean,
    rereadSelection: () -> Triple<String?, Int, Int>?,
    dispatchSelection: (() -> Boolean) -> Boolean? = { action -> action() },
    isInputHeld: () -> Boolean = { false },
): FullSelectionStatus {
    val before = beforeText ?: return FullSelectionStatus.UNREADABLE_TEXT
    if (canFallbackReplaceWithSelection(before, selectionStart, selectionEnd)) {
        return FullSelectionStatus.ALREADY_FULL
    }
    if (!supportsSetSelection) {
        return FullSelectionStatus.SELECTION_NOT_ESTABLISHED
    }
    var blockedByHold = false
    val accepted = dispatchSelection {
        if (isInputHeld()) {
            blockedByHold = true
            false
        } else {
            applySetSelection(0, before.length)
        }
    }
    if (accepted == null) return FullSelectionStatus.CANCELLED
    if (blockedByHold) return FullSelectionStatus.HELD
    if (!accepted) return FullSelectionStatus.SELECTION_NOT_ESTABLISHED
    val (afterText, afterStart, afterEnd) = rereadSelection()
        ?: return FullSelectionStatus.ACCEPTED_UNVERIFIED
    if (afterText != before) {
        return FullSelectionStatus.ACCEPTED_UNVERIFIED
    }
    return if (canFallbackReplaceWithSelection(afterText, afterStart, afterEnd)) {
        FullSelectionStatus.ESTABLISHED_BY_ACTION
    } else {
        FullSelectionStatus.ACCEPTED_UNVERIFIED
    }
}

internal fun verifyReplacementStateBeforeCommit(
    expectedBeforeText: String?,
    rereadText: String?,
    rereadSelectionStart: Int,
    rereadSelectionEnd: Int,
): Boolean {
    val expected = expectedBeforeText ?: return false
    val actual = rereadText ?: return false
    if (actual != expected) return false
    return canFallbackReplaceWithSelection(actual, rereadSelectionStart, rereadSelectionEnd)
}

internal fun executeVerifiedReplacementCommit(
    expectedBeforeText: String?,
    rereadSelection: () -> Triple<String?, Int, Int>?,
    commitText: () -> Unit,
    dispatchCommit: (() -> Boolean) -> Boolean? = { action -> action() },
    isInputHeld: () -> Boolean = { false },
    selectionChangedByAction: Boolean = false,
): AccessibilityProviderResult<Boolean> {
    fun preserveSelection(failure: AccessibilityProviderResult.Failure): AccessibilityProviderResult.Failure =
        if (selectionChangedByAction) failure.withConfirmedSelectionChange() else failure
    val state = rereadSelection()
        ?: return preserveSelection(
            replaceRejected(
                "Cannot replace the field because text and selection could not be reread before commit.",
            ),
        )
    if (!verifyReplacementStateBeforeCommit(expectedBeforeText, state.first, state.second, state.third)) {
        return preserveSelection(
            replaceRejected(
                "Cannot replace the field because text or full selection changed before commit.",
            ),
        )
    }
    var blockedByHold = false
    val dispatched = dispatchCommit {
        if (isInputHeld()) {
            blockedByHold = true
            false
        } else {
            commitText()
            true
        }
    }
    if (dispatched == null) {
        return preserveSelection(cancelledBeforeDispatch<Boolean>() as AccessibilityProviderResult.Failure)
    }
    if (blockedByHold) {
        return preserveSelection(inputHeldBeforeDispatch<Boolean>() as AccessibilityProviderResult.Failure)
    }
    return AccessibilityProviderResult.Success(dispatched)
}

internal fun AccessibilityProviderResult.Failure.withConfirmedSelectionChange():
    AccessibilityProviderResult.Failure = if (
        message.startsWith(SELECTION_CHANGED_PREFIX) &&
        effect == EffectCertainty.MAY_HAVE_OCCURRED &&
        freshObservationRequired
    ) {
        this
    } else {
        copy(
            message = if (message.startsWith(SELECTION_CHANGED_PREFIX)) message else "$SELECTION_CHANGED_PREFIX $message",
            freshObservationRequired = true,
            effect = EffectCertainty.MAY_HAVE_OCCURRED,
        )
    }

private const val SELECTION_CHANGED_PREFIX = "Selection was changed to cover the field before replacement stopped."

internal fun replaceRejected(message: String): AccessibilityProviderResult.Failure =
    textFailure(
        code = REPLACE_REJECTED_CODE,
        message = message,
        retryable = false,
        freshObservationRequired = false,
    )

internal fun replaceSelectionUnverified(message: String): AccessibilityProviderResult.Failure =
    AccessibilityProviderResult.Failure(
        code = REPLACE_REJECTED_CODE,
        message = message,
        retryable = false,
        freshObservationRequired = true,
        effect = EffectCertainty.MAY_HAVE_OCCURRED,
    )

internal fun String.toCodePointStrings(): List<String> = buildList {
    var offset = 0
    while (offset < length) {
        val codePoint = codePointAt(offset)
        add(String(Character.toChars(codePoint)))
        offset += Character.charCount(codePoint)
    }
}

internal fun AccessibilityProviderResult.Failure.afterPartialInput(
    partialMessage: String,
) = copy(
    message = "$partialMessage $message",
    freshObservationRequired = true,
    effect = EffectCertainty.MAY_HAVE_OCCURRED,
)

internal fun staleTextTarget(): AccessibilityProviderResult.Failure = textFailure(
    "stale_target",
    "The focused editor target is stale or no longer focused.",
    retryable = true,
    freshObservationRequired = true,
)

internal fun unsupportedInputMethod(): AccessibilityProviderResult.Failure = textFailure(
    "unsupported_on_surface",
    "The focused editor has no exact Accessibility input connection.",
    retryable = false,
)

internal fun passwordFieldBlocked(): AccessibilityProviderResult.Failure = textFailure(
    "password_field_blocked",
    "Cannot enter text into a password field.",
    retryable = false,
)

internal fun exactSetTextUnavailable(): AccessibilityProviderResult.Failure = textFailure(
    "unsupported_on_surface",
    "Exact selection-aware ACTION_SET_TEXT is unavailable for this editor.",
    retryable = false,
)

internal fun textFailure(
    code: String,
    message: String,
    retryable: Boolean,
    freshObservationRequired: Boolean = false,
) = AccessibilityProviderResult.Failure(code, message, retryable, freshObservationRequired)

internal const val REPLACE_REJECTED_CODE = "replace_rejected"
internal const val REPLACEMENT_NOT_VERIFIED_CODE = "replacement_not_verified"
