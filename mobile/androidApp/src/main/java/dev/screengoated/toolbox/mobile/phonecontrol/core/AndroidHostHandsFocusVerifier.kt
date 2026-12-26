package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity

internal data class TargetedFocusExpectation(
    val expectedEditor: AccessibilityElement? = null,
    val tappedPixelPoint: Pair<Int, Int>? = null,
    val preClickFocusedEditors: List<AccessibilityElement> = emptyList(),
    val originalPackageName: String? = null,
    val originalWindowId: Long? = null,
    val originalDisplayId: Int? = null,
    val allowMissingFocusedEditor: Boolean = false,
)

internal sealed interface TargetAppCheck {
    data class Ok(
        val surface: AndroidSurfaceIdentity?,
        val focusedEditorTarget: PhoneControlTargetIdentity?,
        val focusedEditor: AccessibilityElement? = null,
        val observedPackageName: String? = surface?.packageName,
        val observedWindowId: Long? = surface?.windowId,
        val observedDisplayId: Int? = surface?.displayId,
    ) : TargetAppCheck

    data class Mismatch(val code: String, val reason: String) : TargetAppCheck
}

internal fun pinRecipientFrom(ok: TargetAppCheck.Ok): TargetedFocusExpectation? {
    val pkg = ok.surface?.packageName
        ?: ok.observedPackageName
        ?: ok.focusedEditor?.packageName?.ifBlank { ok.focusedEditor.target.packageOrSurface }
    val winId = ok.surface?.windowId ?: ok.observedWindowId ?: ok.focusedEditor?.target?.windowId
    val dispId = ok.surface?.displayId ?: ok.observedDisplayId ?: ok.focusedEditor?.target?.displayId
    if (ok.focusedEditor == null && pkg == null && winId == null && dispId == null) return null
    return TargetedFocusExpectation(
        expectedEditor = ok.focusedEditor,
        originalPackageName = pkg,
        originalWindowId = winId,
        originalDisplayId = dispId,
        allowMissingFocusedEditor = ok.focusedEditor == null,
    )
}

private fun matchesPinnedSurface(
    front: AccessibilityWindowSnapshot,
    expectation: TargetedFocusExpectation,
): Boolean {
    val frontPkg = front.packageName?.takeIf(String::isNotBlank)
    val samePackage = if (expectation.originalPackageName != null) {
        frontPkg != null && frontPkg.equals(expectation.originalPackageName, ignoreCase = true)
    } else {
        frontPkg == null
    }
    return samePackage &&
        (expectation.originalWindowId == null || front.id.toLong() == expectation.originalWindowId) &&
        (expectation.originalDisplayId == null || front.displayId == expectation.originalDisplayId)
}

internal suspend fun verifyTargetAppAndEditor(
    platform: HandsPlatform,
    expectedApp: String?,
    checkFocusedField: Boolean,
    focusExpectation: TargetedFocusExpectation? = null,
    requireVerifiedRecipient: Boolean = false,
    requireFocusedEditor: Boolean = false,
): TargetAppCheck {
    val expected = expectedApp?.trim()?.takeIf(String::isNotEmpty)
    if (expected == null && focusExpectation == null && !checkFocusedField && !requireVerifiedRecipient) {
        return TargetAppCheck.Ok(null, null)
    }
    val obs = platform.observe()
    if (obs == null) {
        return if (expected == null && focusExpectation == null && !requireVerifiedRecipient) {
            TargetAppCheck.Ok(null, null)
        } else {
            TargetAppCheck.Mismatch(
                when {
                    expected != null -> "wrong_foreground_app"
                    focusExpectation != null -> "focus_not_on_target"
                    else -> "observation_unavailable"
                },
                "No input was sent: foreground app and focus cannot be verified.",
            )
        }
    }
    val front = selectForegroundWindow(obs)
    if (front == null) {
        return if (expected == null && focusExpectation == null && !requireVerifiedRecipient) {
            TargetAppCheck.Ok(null, null)
        } else {
            TargetAppCheck.Mismatch(
                when {
                    expected != null -> "wrong_foreground_app"
                    focusExpectation != null -> "focus_not_on_target"
                    else -> "foreground_window_unavailable"
                },
                "No input was sent: no active foreground window is available.",
            )
        }
    }
    val installedApps = if (expected != null) platform.listApps() else emptyList()
    if (expected != null && !matchesExpectedApp(expected, front.packageName, installedApps)) {
        val actual = front.title?.takeIf(String::isNotBlank) ?: front.packageName.orEmpty().ifBlank { "unknown" }
        return TargetAppCheck.Mismatch(
            "wrong_foreground_app",
            "No input was sent: '$actual' is in front, not '$expected'.",
        )
    }
    var verifiedEditor: AccessibilityElement? = null
    if (checkFocusedField) {
        val focusedEditors = obs.elements.filter { el ->
            el.focused && el.enabled && el.visible && !el.controllerOwned && isEditableElement(el)
        }
        if (expected != null) {
            val frontPkg = front.packageName.orEmpty()
            val mismatched = focusedEditors.firstOrNull { el ->
                val elPkg = el.packageName.ifBlank { el.target.packageOrSurface }
                el.target.windowId != front.id.toLong() ||
                    (frontPkg.isNotBlank() && !elPkg.equals(frontPkg, ignoreCase = true)) ||
                    !matchesExpectedApp(expected, elPkg, installedApps)
            }
            if (mismatched != null) {
                val actualPkg = mismatched.packageName.ifBlank { mismatched.target.packageOrSurface }.ifBlank { "unknown" }
                return TargetAppCheck.Mismatch(
                    "wrong_foreground_app",
                    "No input was sent: focused field belongs to '$actualPkg', not '$expected'.",
                )
            }
        }
        if (focusedEditors.size > 1) {
            return TargetAppCheck.Mismatch(
                "focus_not_on_target",
                "No input was sent: multiple focused editors are ambiguous.",
            )
        }
        if (focusExpectation != null) {
            if (focusExpectation.allowMissingFocusedEditor && focusExpectation.expectedEditor == null) {
                if (requireFocusedEditor) {
                    return TargetAppCheck.Mismatch(
                        "focus_not_on_target",
                        "No input was sent: focus is not on a single editor in the foreground window.",
                    )
                }
                if (!matchesPinnedSurface(front, focusExpectation)) {
                    return TargetAppCheck.Mismatch("focus_not_on_target", "No input was sent: foreground surface changed before dispatch.")
                }
                if (focusedEditors.isNotEmpty()) {
                    return TargetAppCheck.Mismatch("focus_not_on_target", "No input was sent: focused editor changed before dispatch.")
                }
            } else {
                val onWindow = focusedEditors.filter { el ->
                    el.target.displayId == front.displayId && el.target.windowId == front.id.toLong()
                }
                val focused = onWindow.singleOrNull()
                    ?: return TargetAppCheck.Mismatch(
                        "focus_not_on_target",
                        "No input was sent: focus is not on a single editor in the foreground window.",
                    )
                if (focusExpectation.expectedEditor != null) {
                    if (
                        (focusExpectation.originalPackageName != null ||
                            focusExpectation.originalWindowId != null ||
                            focusExpectation.originalDisplayId != null) &&
                        !matchesPinnedSurface(front, focusExpectation)
                    ) {
                        return TargetAppCheck.Mismatch("focus_not_on_target", "No input was sent: foreground surface changed before dispatch.")
                    }
                    if (!matchesIntendedEditor(focusExpectation.expectedEditor, focused)) {
                        return TargetAppCheck.Mismatch(
                            "focus_not_on_target",
                            "No input was sent: focus is not positively verified on the targeted editor.",
                        )
                    }
                } else {
                    val frontPkg = front.packageName?.takeIf(String::isNotBlank)
                    val origPkg = focusExpectation.originalPackageName?.takeIf(String::isNotBlank)
                    val sameSurface = origPkg != null && frontPkg != null && matchesPinnedSurface(front, focusExpectation)
                    if (!sameSurface) {
                        return TargetAppCheck.Mismatch(
                            "focus_not_on_target",
                            "No input was sent: foreground surface changed before the targeted field could be verified.",
                        )
                    }
                    val focusedPkg = focused.packageName.ifBlank { focused.target.packageOrSurface }
                    if (!focusedPkg.equals(frontPkg, ignoreCase = true)) {
                        return TargetAppCheck.Mismatch(
                            "focus_not_on_target",
                            "No input was sent: focused field does not belong to the original foreground surface.",
                        )
                    }
                    val pointInside = focusExpectation.tappedPixelPoint?.let { (px, py) ->
                        px in focused.bounds.left until focused.bounds.right &&
                            py in focused.bounds.top until focused.bounds.bottom
                    } == true
                    val focusMoved = focusExpectation.preClickFocusedEditors.none { prev ->
                        matchesIntendedEditor(prev, focused)
                    }
                    if (!pointInside && !focusMoved) {
                        return TargetAppCheck.Mismatch(
                            "focus_not_on_target",
                            "No input was sent: focus stayed on an editor outside the requested target.",
                        )
                    }
                }
                verifiedEditor = focused
            }
        } else {
            val onWindow = focusedEditors.filter { el ->
                el.target.displayId == front.displayId && el.target.windowId == front.id.toLong()
            }
            if (requireFocusedEditor && onWindow.size != 1) {
                return TargetAppCheck.Mismatch(
                    "focus_not_on_target",
                    "No input was sent: focus is not on a single editor in the foreground window.",
                )
            }
            verifiedEditor = onWindow.singleOrNull()
        }
    }
    val surface = if (obs.generation > 0L && front.displayId >= 0 && front.id >= 0 &&
        front.packageName?.let { it.isNotBlank() && it.none(Char::isWhitespace) } == true
    ) {
        AndroidSurfaceIdentity(
            generation = obs.generation,
            displayId = front.displayId,
            windowId = front.id.toLong(),
            packageName = front.packageName,
        )
    } else {
        null
    }
    val ok = TargetAppCheck.Ok(
        surface = surface,
        focusedEditorTarget = verifiedEditor?.target,
        focusedEditor = verifiedEditor,
        observedPackageName = front.packageName?.takeIf(String::isNotBlank),
        observedWindowId = front.id.takeIf { it >= 0 }?.toLong(),
        observedDisplayId = front.displayId.takeIf { it >= 0 },
    )
    if (requireVerifiedRecipient &&
        (pinRecipientFrom(ok) == null || (ok.surface == null && ok.focusedEditorTarget == null))
    ) {
        return TargetAppCheck.Mismatch(
            "focus_not_on_target",
            "No input was sent: recipient identity cannot be verified.",
        )
    }
    return ok
}

internal fun findEditableAtPoint(obs: AccessibilityObservation?, point: Pair<Int, Int>): AccessibilityElement? {
    if (obs == null) return null
    val (px, py) = point
    val containing = obs.elements.filter { el ->
        el.visible && el.enabled && !el.controllerOwned && isEditableElement(el) &&
            px in el.bounds.left until el.bounds.right &&
            py in el.bounds.top until el.bounds.bottom
    }
    if (containing.isEmpty()) return null
    val minArea = containing.minOf { (it.bounds.right - it.bounds.left).toLong() * (it.bounds.bottom - it.bounds.top).toLong() }
    return containing.filter { (it.bounds.right - it.bounds.left).toLong() * (it.bounds.bottom - it.bounds.top).toLong() == minArea }
        .singleOrNull()
}

internal fun selectForegroundWindow(obs: AccessibilityObservation): AccessibilityWindowSnapshot? {
    val candidates = obs.windows.filter { (it.active || it.focused) && !it.controllerOwned }
    return candidates.firstOrNull { it.active && it.focused }
        ?: candidates.firstOrNull { it.focused }
        ?: candidates.firstOrNull { it.active }
}
