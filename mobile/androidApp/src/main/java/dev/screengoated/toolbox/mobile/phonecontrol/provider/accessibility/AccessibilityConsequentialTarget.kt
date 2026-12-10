package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds

internal const val CONSEQUENTIAL_CONFIRMATION_REQUIRED = "ERR_CONSEQUENTIAL_CONFIRMATION_REQUIRED"
internal const val CONSEQUENTIAL_POINTER_UNPLACED = "ERR_CONSEQUENTIAL_POINTER_UNPLACED"

/**
 * The only structural source of consequential authority today:
 * [structuralNodeAuthority] marks a node that exposes the platform dismiss action.
 */
internal const val PLATFORM_DISMISS_RISK = "platform_dismiss_action"

/**
 * Stable identity of one structurally consequential control. It omits the
 * observation generation and bounds, so it survives re-observation renumbering
 * while the window and node path stay the same.
 */
internal data class AccessibilityConsequentialTarget(
    val displayId: Int,
    val windowId: Long,
    val packageOrSurface: String,
    val nodeIdentity: String,
    val risk: String,
    val role: String,
    /** App-controlled text: untrusted evidence, absent for protected content. */
    val label: String?,
)

/** A single pointer contact point checked against the observed tree before dispatch. */
internal data class PointerActivation(val x: Float, val y: Float)

internal fun dragPointerActivations(
    kind: AccessibilityMutationKind,
    fromX: Float,
    fromY: Float,
    toX: Float,
    toY: Float,
): List<PointerActivation> = if (kind == AccessibilityMutationKind.POINTER_ACTIVATE) {
    listOf(PointerActivation(fromX, fromY), PointerActivation(toX, toY))
} else {
    emptyList()
}

internal fun AccessibilityElement.consequentialTarget(): AccessibilityConsequentialTarget =
    AccessibilityConsequentialTarget(
        displayId = target.displayId,
        windowId = target.windowId,
        packageOrSurface = target.packageOrSurface,
        nodeIdentity = target.nodeOrDocumentIdentity,
        risk = PLATFORM_DISMISS_RISK,
        role = role,
        label = label?.takeUnless { isProtected },
    )

/**
 * The element a tap reaches: the smallest element of the leased window that
 * contains the point and exposes click, or else the smallest one containing it.
 * A tap on inert content inside a clickable consequential row reaches the row.
 */
internal fun AccessibilityObservation.pointerReceiver(
    lease: AccessibilitySurfaceLease,
    activation: PointerActivation,
): AccessibilityElement? {
    val containing = elements.filter { element ->
        element.target.displayId == lease.displayId &&
            element.target.windowId == lease.windowId &&
            element.bounds.containsPoint(activation.x, activation.y)
    }
    return containing.filter { CLICK_ACTION in it.actions }.minByOrNull { it.bounds.area() }
        ?: containing.minByOrNull { it.bounds.area() }
}

/**
 * A tap that reaches a consequential control refuses before dispatch; pointers
 * never confirm. On a truncated capture, a tap no captured element contains on
 * a surface that has a consequential control is refused rather than guessed.
 */
internal fun AccessibilityObservation.consequentialPointerFailure(
    lease: AccessibilitySurfaceLease,
    activation: PointerActivation,
): AccessibilityProviderResult.Failure? {
    val receiver = pointerReceiver(lease, activation)
    if (receiver == null) {
        val surfaceHasConsequential = elements.any { element ->
            element.target.displayId == lease.displayId &&
                element.target.windowId == lease.windowId &&
                element.targetAuthority == AccessibilityTargetAuthority.CONSEQUENTIAL
        }
        return if (truncated && surfaceHasConsequential) unplacedPointer() else null
    }
    if (receiver.targetAuthority != AccessibilityTargetAuthority.CONSEQUENTIAL) return null
    return authorityFailure(
        AccessibilityTargetAuthority.CONSEQUENTIAL,
        AccessibilityMutationKind.POINTER_ACTIVATE,
        confirmed = false,
        target = receiver.consequentialTarget(),
    )
}

private fun unplacedPointer() = AccessibilityProviderResult.Failure(
    code = CONSEQUENTIAL_POINTER_UNPLACED,
    message = "The tap could not be placed on a control of a surface that has a " +
        "consequential control. Observe again and act on the intended control.",
    retryable = true,
    freshObservationRequired = true,
)

private fun TargetBounds.containsPoint(x: Float, y: Float): Boolean =
    x >= left && x < right && y >= top && y < bottom

private fun TargetBounds.area(): Long = (right - left).toLong() * (bottom - top).toLong()

private const val CLICK_ACTION = "click"
