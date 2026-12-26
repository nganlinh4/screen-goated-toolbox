package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.surfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max

/**
 * State-verified toggle execution and exact post-toggle control re-identification.
 *
 * Refuses blind toggles when pre-state cannot be read, skips redundant taps when
 * state already matches, and never falls back to picking an unrelated row solely
 * because it shares a recycled `viewId`.
 */
internal class AndroidHostHandsToggle(
    private val platform: HandsPlatform,
    private val gestures: AndroidHostHandsGestures,
    private val isCancelled: (PhoneControlEffectOwner) -> Boolean,
    private val settleMs: Long = DEFAULT_TOGGLE_SETTLE_MS,
) {
    suspend fun runCheckedToggle(
        nodeId: Int?,
        desiredOn: Boolean,
        obs: AccessibilityObservation?,
        lease: AccessibilitySurfaceLease?,
        hit: TargetResolution.Hit,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): SingleStepOutcome {
        val targetEl = when (val located = resolveTargetElement(nodeId, obs, hit.pixelPoint)) {
            is LocatedToggle.One -> located.element
            LocatedToggle.Unreadable -> return SingleStepOutcome(
                ok = false,
                code = "toggle_state_unreadable",
                note = "Toggle state cannot be read at the target; no tap was sent.",
                resolved = hit.info,
            )
            LocatedToggle.Ambiguous -> return SingleStepOutcome(
                ok = false,
                code = "toggle_target_ambiguous",
                note = "Multiple toggleable controls matched the target coordinates; no tap was sent.",
                resolved = hit.info,
            )
        }
        val beforeState = readToggleState(targetEl) ?: return SingleStepOutcome(
            ok = false,
            code = "toggle_state_unreadable",
            note = "Control does not expose a readable toggle state; no tap was sent.",
            resolved = hit.info,
        )
        if (beforeState == desiredOn) {
            return SingleStepOutcome(
                ok = true,
                code = "ok",
                note = if (desiredOn) "already on" else "already off",
                resolved = hit.info,
            )
        }
        var activeEl = targetEl
        var activeLease = lease
        when (gestures.awaitInputReadyStatus(owner)) {
            InputReadiness.CANCELLED -> return SingleStepOutcome(false, "stopped", "withdrawn", hit.info)
            InputReadiness.READY -> Unit
            InputReadiness.RESUMED_AFTER_HOLD -> when (val reval = revalidateToggle(activeEl, desiredOn, hit)) {
                is ToggleReval.AlreadyDone -> return reval.outcome
                is ToggleReval.Failed -> return reval.outcome
                is ToggleReval.Ready -> {
                    activeEl = reval.element
                    activeLease = reval.lease
                }
            }
        }
        if (isCancelled(owner)) {
            return SingleStepOutcome(false, "stopped", "withdrawn", hit.info)
        }
        val verb = if (activeEl.checked != null) AccessibilityActionVerb.TOGGLE else AccessibilityActionVerb.CLICK
        val direct = platform.actNode(activeEl.id, verb, null)
        if (direct.code == "operation_cancelled" || isCancelled(owner)) {
            return SingleStepOutcome(false, "stopped", "withdrawn", hit.info)
        }
        val actionOutcome = when {
            direct.ok -> direct
            direct.certainty == HandsEffectCertainty.PROVEN_NO_EFFECT && activeLease != null -> {
                var fallbackPoint = hit.pixelPoint
                var fallbackLease = activeLease
                when (gestures.awaitInputReadyStatus(owner)) {
                    InputReadiness.CANCELLED -> return SingleStepOutcome(false, "stopped", "withdrawn", hit.info)
                    InputReadiness.READY -> Unit
                    InputReadiness.RESUMED_AFTER_HOLD -> when (val reval = revalidateToggle(activeEl, desiredOn, hit)) {
                        is ToggleReval.AlreadyDone -> return reval.outcome
                        is ToggleReval.Failed -> return reval.outcome
                        is ToggleReval.Ready -> {
                            activeEl = reval.element
                            fallbackLease = reval.lease
                            val b = activeEl.bounds
                            fallbackPoint = ((b.left + b.right) / 2) to ((b.top + b.bottom) / 2)
                        }
                    }
                }
                if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn", hit.info)
                val (px, py) = fallbackPoint
                platform.tapPoint(fallbackLease, px.toFloat(), py.toFloat(), null, owner, expectedVisualRevision)
            }
            direct.certainty == HandsEffectCertainty.UNCERTAIN -> {
                val uncertainCode = direct.code.takeIf { it.isNotBlank() && it != "ok" } ?: "postcondition_unverified"
                return verifyToggleAfterAction(
                    targetEl = activeEl,
                    desiredOn = desiredOn,
                    hit = hit,
                    owner = owner,
                    unverifiedCode = uncertainCode,
                    unverifiedMessage = direct.message,
                )
            }
            else -> direct
        }
        if (actionOutcome.code == "operation_cancelled" || isCancelled(owner)) {
            return SingleStepOutcome(false, "stopped", "withdrawn", hit.info)
        }
        if (!actionOutcome.ok) {
            return SingleStepOutcome(false, actionOutcome.code, actionOutcome.message, hit.info)
        }
        return verifyToggleAfterAction(activeEl, desiredOn, hit, owner)
    }

    private suspend fun revalidateToggle(
        targetEl: AccessibilityElement,
        desiredOn: Boolean,
        hit: TargetResolution.Hit,
    ): ToggleReval {
        val freshObs = platform.observe() ?: return ToggleReval.Failed(
            SingleStepOutcome(false, "stale_target", "Screen unavailable when resuming toggle after hold.", hit.info),
        )
        val front = selectForegroundWindow(freshObs) ?: return ToggleReval.Failed(
            SingleStepOutcome(false, "stale_target", "No foreground window when resuming toggle after hold.", hit.info),
        )
        val freshLease = front.surfaceLease(freshObs.generation) ?: return ToggleReval.Failed(
            SingleStepOutcome(false, "surface_unavailable", "No surface lease when resuming toggle after hold.", hit.info),
        )
        val reid = reidentifyToggleElement(targetEl, freshObs)
        if (reid !is ToggleReidentification.Found) {
            val code = if (reid == ToggleReidentification.Ambiguous) "toggle_target_ambiguous" else "stale_target"
            return ToggleReval.Failed(
                SingleStepOutcome(false, code, "Toggle target changed or disappeared while input was held.", hit.info),
            )
        }
        val freshState = readToggleState(reid.element) ?: return ToggleReval.Failed(
            SingleStepOutcome(false, "toggle_state_unreadable", "Toggle state cannot be read after resuming from hold.", hit.info),
        )
        if (freshState == desiredOn) {
            return ToggleReval.AlreadyDone(
                SingleStepOutcome(true, "ok", if (desiredOn) "already on" else "already off", hit.info),
            )
        }
        return ToggleReval.Ready(reid.element, freshLease)
    }

    private sealed interface ToggleReval {
        data class Ready(val element: AccessibilityElement, val lease: AccessibilitySurfaceLease) : ToggleReval
        data class AlreadyDone(val outcome: SingleStepOutcome) : ToggleReval
        data class Failed(val outcome: SingleStepOutcome) : ToggleReval
    }

    private suspend fun verifyToggleAfterAction(
        targetEl: AccessibilityElement,
        desiredOn: Boolean,
        hit: TargetResolution.Hit,
        owner: PhoneControlEffectOwner,
        unverifiedCode: String? = null,
        unverifiedMessage: String? = null,
    ): SingleStepOutcome {
        if (!gestures.cancellableWait(settleMs, owner)) {
            return SingleStepOutcome(false, "stopped", "withdrawn", hit.info)
        }
        val afterObs = platform.observe() ?: return SingleStepOutcome(
            ok = false,
            code = unverifiedCode ?: "target_disappeared",
            note = unverifiedMessage ?: "Updated accessibility state was unavailable after toggling.",
            resolved = hit.info,
        )
        val afterEl = when (val match = reidentifyToggleElement(targetEl, afterObs)) {
            is ToggleReidentification.Found -> match.element
            ToggleReidentification.Missing -> return SingleStepOutcome(
                ok = false,
                code = unverifiedCode ?: "target_disappeared",
                note = unverifiedMessage ?: "Toggled control could not be re-identified in the updated view.",
                resolved = hit.info,
            )
            ToggleReidentification.Ambiguous -> return SingleStepOutcome(
                ok = false,
                code = "toggle_target_ambiguous",
                note = "Multiple controls matched the toggled target in the updated view.",
                resolved = hit.info,
            )
        }
        val afterState = readToggleState(afterEl) ?: return SingleStepOutcome(
            ok = false,
            code = unverifiedCode ?: "postcondition_unverified",
            note = unverifiedMessage ?: "Control no longer exposes a readable toggle state after toggling.",
            resolved = hit.info,
        )
        return if (afterState == desiredOn) {
            SingleStepOutcome(true, "ok", if (desiredOn) "turned on" else "turned off", hit.info)
        } else {
            SingleStepOutcome(
                ok = false,
                code = unverifiedCode ?: "postcondition_not_verified",
                note = "Control stayed ${if (afterState) "on" else "off"} after toggling.",
                resolved = hit.info,
            )
        }
    }

    private fun resolveTargetElement(
        nodeId: Int?,
        obs: AccessibilityObservation?,
        pixelPoint: Pair<Int, Int>,
    ): LocatedToggle {
        if (obs == null) return LocatedToggle.Unreadable
        if (nodeId != null) {
            val match = obs.elements.firstOrNull { it.id == nodeId } ?: return LocatedToggle.Unreadable
            return if (readToggleState(match) != null) LocatedToggle.One(match) else LocatedToggle.Unreadable
        }
        val (px, py) = pixelPoint
        val containing = obs.elements.filter { el ->
            el.visible && !el.controllerOwned &&
                px in el.bounds.left until el.bounds.right &&
                py in el.bounds.top until el.bounds.bottom &&
                readToggleState(el) != null
        }
        if (containing.isEmpty()) return LocatedToggle.Unreadable
        val minArea = containing.minOf { boundsArea(it.bounds) }
        val smallest = containing.filter { boundsArea(it.bounds) == minArea }
        return if (smallest.size == 1) LocatedToggle.One(smallest.single()) else LocatedToggle.Ambiguous
    }

    private sealed interface LocatedToggle {
        data class One(val element: AccessibilityElement) : LocatedToggle
        data object Unreadable : LocatedToggle
        data object Ambiguous : LocatedToggle
    }

    companion object {
        const val DEFAULT_TOGGLE_SETTLE_MS = 120L
    }
}

private const val MIN_AXIS_TOLERANCE_PX = 48.0
private const val AXIS_TOLERANCE_RATIO = 0.75
private const val IOU_CLEAR_MARGIN = 0.1
private const val DIST_CLEAR_MARGIN_PX = 8.0

internal sealed interface ToggleReidentification {
    data class Found(val element: AccessibilityElement) : ToggleReidentification
    data object Missing : ToggleReidentification
    data object Ambiguous : ToggleReidentification
}

/**
 * Re-identifies the exact same control across observations without letting a
 * recycled `viewId` or shifted traversal index match a different row.
 */
internal fun reidentifyToggleElement(
    before: AccessibilityElement,
    afterObs: AccessibilityObservation,
): ToggleReidentification {
    val compatible = afterObs.elements.filter { el ->
        el.visible && !el.controllerOwned &&
            el.target.windowId == before.target.windowId &&
            el.packageName.equals(before.packageName, ignoreCase = true) &&
            el.role == before.role
    }
    if (compatible.isEmpty()) return ToggleReidentification.Missing

    val beforeIdentity = before.target.nodeOrDocumentIdentity.trim()
    val beforeHasLabel = !before.label.isNullOrBlank()
    val labelCompatible = compatible.filter { labelsMatch(before, it) }

    if (beforeIdentity.isNotEmpty()) {
        val exactIdMatches = compatible.filter { it.target.nodeOrDocumentIdentity == beforeIdentity }
        if (exactIdMatches.size == 1) {
            val candidate = exactIdMatches.single()
            val viewCompatible = before.viewId == null || candidate.viewId == before.viewId
            val spatiallyClose = isSpatiallyConsistent(before.bounds, candidate.bounds)
            val uniqueLabelMatch = beforeHasLabel && labelCompatible.size == 1 && labelCompatible.single() === candidate
            if (viewCompatible && labelsMatch(before, candidate) && (spatiallyClose || uniqueLabelMatch)) {
                return ToggleReidentification.Found(candidate)
            }
        }
    }

    val beforeArea = toCoreArea(before.bounds)
    data class ScoredCandidate(val element: AccessibilityElement, val iou: Double, val distance: Double)
    val nearby = labelCompatible
        .filter { el -> before.viewId == null || el.viewId == before.viewId }
        .filter { el -> isSpatiallyConsistent(before.bounds, el.bounds) }
        .map { el ->
            ScoredCandidate(
                element = el,
                iou = beforeArea.iou(toCoreArea(el.bounds)),
                distance = centerDistance(before.bounds, el.bounds),
            )
        }
        .sortedWith(compareByDescending<ScoredCandidate> { it.iou }.thenBy { it.distance })

    if (nearby.isEmpty()) return ToggleReidentification.Missing
    if (nearby.size == 1) return ToggleReidentification.Found(nearby.single().element)

    val best = nearby[0]
    val second = nearby[1]
    val clearlyBetterIou = best.iou - second.iou >= IOU_CLEAR_MARGIN
    val clearlyCloser = second.distance - best.distance >= DIST_CLEAR_MARGIN_PX
    return if (clearlyBetterIou || clearlyCloser) {
        ToggleReidentification.Found(best.element)
    } else {
        ToggleReidentification.Ambiguous
    }
}

private fun labelsMatch(before: AccessibilityElement, after: AccessibilityElement): Boolean {
    val beforeNorm = before.label?.let(::plainControlName).orEmpty()
    val afterNorm = after.label?.let(::plainControlName).orEmpty()
    return beforeNorm == afterNorm
}

private fun isSpatiallyConsistent(before: TargetBounds, after: TargetBounds): Boolean {
    val beforeArea = toCoreArea(before)
    val afterArea = toCoreArea(after)
    if (beforeArea.iou(afterArea) > 0.0) return true
    val dx = abs(boundsCenterX(before) - boundsCenterX(after))
    val dy = abs(boundsCenterY(before) - boundsCenterY(after))
    val tolX = max((before.right - before.left) * AXIS_TOLERANCE_RATIO, MIN_AXIS_TOLERANCE_PX)
    val tolY = max((before.bottom - before.top) * AXIS_TOLERANCE_RATIO, MIN_AXIS_TOLERANCE_PX)
    return dx <= tolX && dy <= tolY
}

private fun boundsArea(b: TargetBounds): Long =
    max(0, b.right - b.left).toLong() * max(0, b.bottom - b.top).toLong()

private fun boundsCenterX(b: TargetBounds): Double = (b.left + b.right) / 2.0
private fun boundsCenterY(b: TargetBounds): Double = (b.top + b.bottom) / 2.0

private fun centerDistance(a: TargetBounds, b: TargetBounds): Double =
    hypot(boundsCenterX(a) - boundsCenterX(b), boundsCenterY(a) - boundsCenterY(b))

private fun toCoreArea(b: TargetBounds): CoreArea =
    CoreArea.fromEdges(b.left, b.top, b.right, b.bottom)
