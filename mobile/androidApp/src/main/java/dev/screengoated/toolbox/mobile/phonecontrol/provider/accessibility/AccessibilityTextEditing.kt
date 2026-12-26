package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import android.accessibilityservice.InputMethod
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.annotation.RequiresApi
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.service.SgtAccessibilityService
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

internal data class AccessibilityTextTarget(
    val id: Int,
    val identity: PhoneControlTargetIdentity,
    val authority: AccessibilityTargetAuthority,
    val isProtected: Boolean = false,
)

internal data class AccessibilityTextOutcome(
    val code: String,
    val provider: String,
    val generation: Long,
    val effect: EffectCertainty,
    val snapshotInvalidated: Boolean,
    val freshObservationRequired: Boolean,
    val insertedCodePoints: Int = 0,
    val completedKeyGroups: Int = 0,
    val submitted: Boolean = false,
    val message: String? = null,
)

internal suspend fun findFocusedAccessibilityTextTarget(
    provider: PhoneControlAccessibilityProvider,
    surface: AndroidSurfaceIdentity? = null,
): AccessibilityProviderResult<AccessibilityTextTarget> {
    val observed = when (val result = provider.observe()) {
        is AccessibilityProviderResult.Failure -> return result
        is AccessibilityProviderResult.Success -> result.value
    }
    observed.activeOsOwnedUserStepFailure()?.let { return it }
    if (surface != null) {
        val currentSurface = observed.windows.singleOrNull { window ->
            window.displayId == surface.displayId &&
                window.id.toLong() == surface.windowId &&
                window.packageName.orEmpty() == surface.packageName
        }
        if (surface.generation != observed.generation ||
            currentSurface == null || !currentSurface.active || !currentSurface.focused
        ) {
            return staleTextTarget()
        }
    }
    val focusedWindows = observed.windows.filter { it.active || it.focused }
        .map { it.displayId to it.id.toLong() }
        .toSet()
    val candidates = observed.elements.filter { element ->
        element.focused &&
            element.enabled &&
            element.visible &&
            !element.controllerOwned &&
            (element.role == "text_field" || "fill" in element.actions) &&
            (focusedWindows.isEmpty() ||
                (element.target.displayId to element.target.windowId) in focusedWindows) &&
            (surface == null || (
                element.target.displayId == surface.displayId &&
                    element.target.windowId == surface.windowId &&
                    element.target.packageOrSurface == surface.packageName
                ))
    }
    return when (candidates.size) {
        1 -> {
            val single = candidates.single()
            if (single.isProtected) {
                passwordFieldBlocked()
            } else {
                AccessibilityProviderResult.Success(
                    AccessibilityTextTarget(
                        single.id,
                        single.target,
                        single.targetAuthority,
                        isProtected = single.isProtected,
                    ),
                )
            }
        }
        0 -> textFailure(
            "focused_editor_unavailable",
            "No focused editable Accessibility target is available.",
            retryable = true,
            freshObservationRequired = true,
        )
        else -> textFailure(
            "focused_editor_ambiguous",
            "More than one focused editable target is visible.",
            retryable = true,
            freshObservationRequired = true,
        )
    }
}

internal fun rejectProtectedTextTarget(
    target: AccessibilityTextTarget,
): AccessibilityProviderResult.Failure? =
    if (target.isProtected) passwordFieldBlocked() else null

internal suspend fun performAccessibilityTextEdit(
    provider: PhoneControlAccessibilityProvider,
    target: AccessibilityTextTarget,
    text: String,
    slow: Boolean,
    pressEnter: Boolean,
    replaceAll: Boolean = false,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<AccessibilityTextOutcome> {
    rejectProtectedTextTarget(target)?.let { return it }
    val lease = currentTextLease(provider, target) ?: return staleTextTarget()
    if (text.isEmpty() && !pressEnter && !replaceAll) {
        return AccessibilityProviderResult.Success(
            AccessibilityTextOutcome(
                code = "ok",
                provider = ACCESSIBILITY_PROVIDER,
                generation = provider.observationGeneration,
                effect = EffectCertainty.PROVEN_NO_EFFECT,
                snapshotInvalidated = false,
                freshObservationRequired = false,
            ),
        )
    }
    provider.validateTargetMutation(lease)?.let { return it }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        val ownedEffect = OwnedAccessibilityEffect.begin()
        var platformSettled = false
        try {
            when (val session = prepareInputSession(provider, lease, replaceAll, ownedEffect, isInputHeld)) {
                is AccessibilityProviderResult.Success -> {
                    val result = commitViaInputMethod(
                        provider,
                        lease,
                        session.value,
                        text,
                        slow,
                        pressEnter,
                        replaceAll,
                        ownedEffect,
                        isInputHeld,
                    )
                    if (result is AccessibilityProviderResult.Success &&
                        result.value.code != "stale_target" &&
                        result.value.code != "partial"
                    ) {
                        platformSettled = true
                    }
                    return result
                }
                is AccessibilityProviderResult.Failure -> if (
                    pressEnter || replaceAll ||
                        session.code == "operation_cancelled" ||
                        session.code == INPUT_HELD_CODE
                ) {
                    return session
                }
            }
        } finally {
            try {
                if (ownedEffect.wasAccepted && !platformSettled) {
                    withContext(NonCancellable) { delay(CANCELLED_INPUT_SETTLE_DELAY_MS) }
                }
            } finally {
                ownedEffect.close()
            }
        }
    } else if (pressEnter || replaceAll) {
        return if (replaceAll) {
            replaceRejected("Whole-field replacement fallback requires an exact Accessibility input connection.")
        } else {
            unsupportedInputMethod()
        }
    }
    return setTextOnFreshNode(provider, lease, text, replaceAll, isInputHeld)
}

internal fun currentTextLease(
    provider: PhoneControlAccessibilityProvider,
    target: AccessibilityTextTarget,
): AccessibilityTargetLease? {
    val lease = provider.currentLease(target.id) ?: return null
    return lease.takeIf {
        it.identity == target.identity &&
            it.authority == target.authority &&
            provider.currentCaptureGeneration() == it.identity.snapshotGeneration &&
            provider.observationGeneration == it.identity.snapshotGeneration
    }
}

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
internal suspend fun prepareInputSession(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilityTargetLease,
    replaceAll: Boolean = false,
    ownedEffect: OwnedAccessibilityEffect? = null,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<InputSession> {
    val localEffect = if (ownedEffect == null) OwnedAccessibilityEffect.begin() else null
    val activeEffect = ownedEffect ?: checkNotNull(localEffect)
    try {
        return provider.onServiceMain { service ->
            provider.validateTargetMutation(lease)
                ?.let { return@onServiceMain it }
            val node = resolveExactFocusedEditor(service, lease)
                ?: return@onServiceMain staleTextTarget()
            if (node.isPassword) {
                return@onServiceMain passwordFieldBlocked()
            }
            val inputMethod = service.inputMethod
                ?: return@onServiceMain unsupportedInputMethod()
            val editor = inputMethod.currentInputEditorInfo
                ?: return@onServiceMain unsupportedInputMethod()
            val connection = inputMethod.currentInputConnection
                ?: return@onServiceMain unsupportedInputMethod()
            if (!inputMethod.currentInputStarted || editor.packageName != lease.identity.packageOrSurface) {
                return@onServiceMain unsupportedInputMethod()
            }
            val beforeText = node.text?.toString().takeUnless { node.isPassword }
            var selectionStart = node.textSelectionStart
            var selectionEnd = node.textSelectionEnd
            var selectionChangedByAction = false
            if (replaceAll) {
                val status = establishFullSelection(
                    beforeText = beforeText,
                    selectionStart = selectionStart,
                    selectionEnd = selectionEnd,
                    supportsSetSelection = node.supportsAction(AccessibilityNodeInfo.ACTION_SET_SELECTION),
                    applySetSelection = { start, end ->
                        node.performAction(
                            AccessibilityNodeInfo.ACTION_SET_SELECTION,
                            Bundle().apply {
                                putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, start)
                                putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, end)
                            },
                        )
                    },
                    rereadSelection = {
                        resolveExactFocusedEditor(service, lease)?.takeUnless { it.isPassword }?.let { refreshed ->
                            Triple(refreshed.text?.toString(), refreshed.textSelectionStart, refreshed.textSelectionEnd)
                        }
                    },
                    dispatchSelection = activeEffect::dispatchBoolean,
                    isInputHeld = isInputHeld,
                )
                when (status) {
                    FullSelectionStatus.UNREADABLE_TEXT -> return@onServiceMain replaceRejected(
                        "Cannot replace the field because its current text is unreadable.",
                    )
                    FullSelectionStatus.SELECTION_NOT_ESTABLISHED -> return@onServiceMain replaceRejected(
                        "Cannot replace the field because full selection could not be established on the editor.",
                    )
                    FullSelectionStatus.ACCEPTED_UNVERIFIED -> return@onServiceMain replaceSelectionUnverified(
                        "Selection change was accepted, but full selection could not be verified on the editor.",
                    )
                    FullSelectionStatus.CANCELLED -> return@onServiceMain cancelledBeforeDispatch()
                    FullSelectionStatus.HELD -> return@onServiceMain inputHeldBeforeDispatch()
                    FullSelectionStatus.ALREADY_FULL -> if (!beforeText.isNullOrEmpty()) {
                        selectionStart = 0
                        selectionEnd = beforeText.length
                    }
                    FullSelectionStatus.ESTABLISHED_BY_ACTION -> {
                        selectionChangedByAction = true
                        if (!beforeText.isNullOrEmpty()) {
                            selectionStart = 0
                            selectionEnd = beforeText.length
                        }
                    }
                }
            }
            AccessibilityProviderResult.Success(
                InputSession(
                    connection = connection,
                    binding = InputBinding(editor.packageName, editor.fieldId),
                    beforeText = beforeText,
                    selectionStart = selectionStart,
                    selectionEnd = selectionEnd,
                    selectionChangedByAction = selectionChangedByAction,
                ),
            )
        }
    } finally {
        if (localEffect != null) {
            try {
                if (localEffect.wasAccepted) {
                    withContext(NonCancellable) { delay(CANCELLED_INPUT_SETTLE_DELAY_MS) }
                }
            } finally {
                localEffect.close()
            }
        }
    }
}

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
private suspend fun commitViaInputMethod(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilityTargetLease,
    session: InputSession,
    text: String,
    slow: Boolean,
    pressEnter: Boolean,
    replaceAll: Boolean,
    ownedEffect: OwnedAccessibilityEffect,
    isInputHeld: () -> Boolean,
): AccessibilityProviderResult<AccessibilityTextOutcome> {
    val chunks = when {
        replaceAll && text.isEmpty() && session.beforeText.isNullOrEmpty() -> emptyList()
        replaceAll -> listOf(text)
        slow -> text.toCodePointStrings()
        else -> listOf(text).filter(String::isNotEmpty)
    }
    if (chunks.isEmpty() && !pressEnter && replaceAll && session.beforeText == text) {
        return AccessibilityProviderResult.Success(
            AccessibilityTextOutcome(
                code = "ok",
                provider = INPUT_METHOD_PROVIDER,
                generation = provider.observationGeneration,
                effect = EffectCertainty.VERIFIED,
                snapshotInvalidated = false,
                freshObservationRequired = false,
            ),
        )
    }
    var inserted = 0
    for (chunk in chunks) {
        currentCoroutineContext().ensureActive()
        val dispatch = provider.onServiceMain(failureEffect = EffectCertainty.UNKNOWN) { service ->
            provider.validateTargetMutation(lease)
                ?.let { return@onServiceMain it }
            if (!matchesInputBinding(service, lease, session.binding)) {
                return@onServiceMain AccessibilityProviderResult.Success(false)
            }
            if (replaceAll) {
                executeVerifiedReplacementCommit(
                    expectedBeforeText = session.beforeText,
                    rereadSelection = {
                        resolveStableFocusedEditor(service, lease)?.takeUnless { it.isPassword }?.let { node ->
                            Triple(node.text?.toString(), node.textSelectionStart, node.textSelectionEnd)
                        }
                    },
                    commitText = { session.connection.commitText(chunk, 1, null) },
                    dispatchCommit = ownedEffect::dispatchBoolean,
                    isInputHeld = isInputHeld,
                    selectionChangedByAction = session.selectionChangedByAction && inserted == 0,
                )
            } else {
                var blockedByHold = false
                val dispatched = ownedEffect.dispatchBoolean {
                    if (isInputHeld()) {
                        blockedByHold = true
                        false
                    } else {
                        session.connection.commitText(chunk, 1, null)
                        true
                    }
                }
                when {
                    dispatched == null -> cancelledBeforeDispatch()
                    blockedByHold -> inputHeldBeforeDispatch()
                    else -> AccessibilityProviderResult.Success(dispatched)
                }
            }
        }
        when (dispatch) {
            is AccessibilityProviderResult.Failure -> {
                if (inserted == 0) {
                    if (session.selectionChangedByAction) {
                        provider.invalidate("input_method_selection_changed_before_abort")
                        return dispatch.withConfirmedSelectionChange()
                    }
                    return dispatch
                }
                provider.invalidate("input_method_authority_changed")
                return dispatch.afterPartialInput("Text entry stopped after $inserted code points.")
            }
            is AccessibilityProviderResult.Success -> if (!dispatch.value) {
                if (inserted > 0) {
                    provider.invalidate("input_method_target_changed")
                    return AccessibilityProviderResult.Success(
                        partialTextOutcome(
                            provider,
                            inserted,
                            "The focused editor changed or rejected text input.",
                        ),
                    )
                }
                if (session.selectionChangedByAction) {
                    provider.invalidate("input_method_selection_changed_target_changed")
                    return AccessibilityProviderResult.Success(
                        AccessibilityTextOutcome(
                            code = "stale_target",
                            provider = INPUT_METHOD_PROVIDER,
                            generation = provider.observationGeneration,
                            effect = EffectCertainty.MAY_HAVE_OCCURRED,
                            snapshotInvalidated = true,
                            freshObservationRequired = true,
                            insertedCodePoints = 0,
                            message = "Selection was changed to cover the field before the focused editor changed or rejected text input.",
                        ),
                    )
                }
                return AccessibilityProviderResult.Success(
                    partialTextOutcome(
                        provider,
                        inserted,
                        "The focused editor changed or rejected text input.",
                    ),
                )
            }
        }
        inserted += chunk.codePointCount(0, chunk.length)
        if (slow) delay(SLOW_INPUT_DELAY_MS)
    }
    if (pressEnter) {
        when (val dispatched = sendAccessibilityKeyGroup(
                provider,
                lease,
                session.connection,
                session.binding,
                AccessibilityKeyGroup(listOf(KeyEvent.KEYCODE_ENTER)),
                ENTER_HOLD_MS,
                isInputHeld,
            )) {
            is AccessibilityProviderResult.Failure -> {
                if (inserted == 0) return dispatched
                provider.invalidate("input_method_authority_changed_before_enter")
                return dispatched.afterPartialInput("Text was entered, but Enter was not dispatched.")
            }
            is AccessibilityProviderResult.Success -> if (!dispatched.value) {
                if (inserted > 0) provider.invalidate("input_method_unavailable_before_enter")
                return AccessibilityProviderResult.Success(
                    partialTextOutcome(provider, inserted, "Text was entered, but Enter was not dispatched."),
                )
            }
        }
    }
    provider.invalidate("accessibility_input_method_text")
    withContext(NonCancellable) { delay(TEXT_POSTCONDITION_DELAY_MS) }
    val verified = if (pressEnter) {
        false
    } else {
        verifyExpectedNodeText(provider, lease, session.beforeText, session.selectionStart, session.selectionEnd, text, replaceAll)
    }
    val outcomeCode = textEditOutcomeCode(replaceAll = replaceAll, verified = verified)
    val mutated = text.isNotEmpty() || pressEnter || (replaceAll && chunks.isNotEmpty())
    return AccessibilityProviderResult.Success(
        AccessibilityTextOutcome(
            code = outcomeCode,
            provider = INPUT_METHOD_PROVIDER,
            generation = provider.observationGeneration,
            effect = if (verified) EffectCertainty.VERIFIED else EffectCertainty.MAY_HAVE_OCCURRED,
            snapshotInvalidated = mutated,
            freshObservationRequired = mutated,
            insertedCodePoints = inserted,
            submitted = pressEnter,
            message = if (outcomeCode == REPLACEMENT_NOT_VERIFIED_CODE) {
                "Replacement was committed, but the field did not match the requested text."
            } else {
                null
            },
        ),
    )
}

internal fun resolveExactFocusedEditor(
    service: SgtAccessibilityService,
    lease: AccessibilityTargetLease,
): AccessibilityNodeInfo? = resolveTextAccessibilityNode(service, lease)?.takeIf { node ->
    node.matches(lease) && node.isFocused && writableEditor(node, service, lease)
}

internal fun resolveStableFocusedEditor(
    service: SgtAccessibilityService,
    lease: AccessibilityTargetLease,
): AccessibilityNodeInfo? = resolveTextAccessibilityNode(service, lease)?.takeIf { node ->
    node.matchesStableTextTarget(lease) && node.isFocused && writableEditor(node, service, lease)
}

private fun writableEditor(
    node: AccessibilityNodeInfo,
    service: SgtAccessibilityService,
    lease: AccessibilityTargetLease,
): Boolean = !lease.accessibilityOverlay &&
    lease.identity.packageOrSurface != service.packageName &&
    !node.isPassword &&
    node.isVisibleToUser &&
    node.isEnabled &&
    (node.isEditable || node.supportsAction(AccessibilityNodeInfo.ACTION_SET_TEXT))

private fun resolveTextAccessibilityNode(
    service: SgtAccessibilityService,
    lease: AccessibilityTargetLease,
): AccessibilityNodeInfo? = resolveAccessibilityNodeAtPath(service, lease)

private fun AccessibilityNodeInfo.matchesStableTextTarget(lease: AccessibilityTargetLease): Boolean {
    val fingerprint = lease.fingerprint
    return packageName?.toString().orEmpty().ifBlank { "unknown" } == fingerprint.packageName &&
        className?.toString() == fingerprint.className &&
        viewIdResourceName == fingerprint.viewId &&
        actionList.map { it.id }.toSet() == fingerprint.actions &&
        android.graphics.Rect().also(::getBoundsInScreen).let { bounds ->
            bounds.left == fingerprint.bounds.left &&
                bounds.top == fingerprint.bounds.top &&
                bounds.right == fingerprint.bounds.right &&
                bounds.bottom == fingerprint.bounds.bottom
        }
}

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
internal fun matchesInputBinding(
    service: SgtAccessibilityService,
    lease: AccessibilityTargetLease,
    binding: InputBinding,
): Boolean {
    val node = resolveStableFocusedEditor(service, lease) ?: return false
    val input = service.inputMethod ?: return false
    val editor = input.currentInputEditorInfo ?: return false
    return node.isFocused && input.currentInputStarted && input.currentInputConnection != null &&
        editor.packageName == binding.packageName && editor.fieldId == binding.fieldId
}

private suspend fun verifyExpectedNodeText(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilityTargetLease,
    beforeText: String?,
    selectionStart: Int,
    selectionEnd: Int,
    inserted: String,
    replaceAll: Boolean,
): Boolean {
    val expected = expectedAfterReplacement(beforeText, inserted, selectionStart, selectionEnd, replaceAll)
        ?: return false
    val result = provider.onServiceMain { service ->
        AccessibilityProviderResult.Success(
            resolveStableFocusedEditor(service, lease)?.text?.toString() == expected,
        )
    }
    return (result as? AccessibilityProviderResult.Success)?.value == true
}

private fun partialTextOutcome(
    provider: PhoneControlAccessibilityProvider,
    inserted: Int,
    message: String,
) = AccessibilityTextOutcome(
    code = if (inserted == 0) "stale_target" else "partial",
    provider = INPUT_METHOD_PROVIDER,
    generation = provider.observationGeneration,
    effect = if (inserted == 0) EffectCertainty.PROVEN_NO_EFFECT else EffectCertainty.MAY_HAVE_OCCURRED,
    snapshotInvalidated = inserted > 0,
    freshObservationRequired = true,
    insertedCodePoints = inserted,
    message = message,
)

internal data class InputBinding(val packageName: String, val fieldId: Int)

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
internal data class InputSession(
    val connection: InputMethod.AccessibilityInputConnection,
    val binding: InputBinding,
    val beforeText: String?,
    val selectionStart: Int,
    val selectionEnd: Int,
    val selectionChangedByAction: Boolean = false,
)

internal const val ACCESSIBILITY_PROVIDER = "accessibility"
internal const val INPUT_METHOD_PROVIDER = "accessibility_input_method"
internal const val TEXT_POSTCONDITION_DELAY_MS = 120L
private const val SLOW_INPUT_DELAY_MS = 12L
private const val CANCELLED_INPUT_SETTLE_DELAY_MS = 40L
private const val ENTER_HOLD_MS = 45L
