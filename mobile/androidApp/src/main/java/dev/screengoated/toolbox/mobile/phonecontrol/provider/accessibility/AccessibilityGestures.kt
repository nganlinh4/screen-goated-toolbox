package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.graphics.Path
import android.os.Build
import android.view.Display
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.ceil
import kotlin.math.floor

internal suspend fun dispatchAccessibilityClick(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilitySurfaceLease,
    x: Float,
    y: Float,
    expectedVisualRevision: Long?,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<AccessibilityGestureOutcome> {
    if (!x.isFinite() || !y.isFinite() || x < 0f || y < 0f) {
        return invalidGesture(provider.observationGeneration, "Click coordinates are invalid.")
    }
    if (!lease.bounds.contains(x, y)) {
        return invalidGesture(provider.observationGeneration, "Click coordinates are outside the leased surface.")
    }
    return dispatchGesture(
        provider,
        lease,
        Path().apply { moveTo(x, y) },
        CLICK_DURATION_MS,
        gestureBounds(x, y, x, y),
        expectedVisualRevision,
        isInputHeld,
    )
}

internal suspend fun dispatchAccessibilitySwipe(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilitySurfaceLease,
    fromX: Float,
    fromY: Float,
    toX: Float,
    toY: Float,
    durationMs: Long,
    expectedVisualRevision: Long?,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<AccessibilityGestureOutcome> {
    val points = listOf(fromX, fromY, toX, toY)
    if (points.any { !it.isFinite() || it < 0f } || durationMs !in 50L..10_000L) {
        return invalidGesture(provider.observationGeneration, "Swipe geometry or duration is invalid.")
    }
    if (!lease.bounds.contains(fromX, fromY) || !lease.bounds.contains(toX, toY)) {
        return invalidGesture(provider.observationGeneration, "Swipe endpoints are outside the leased surface.")
    }
    val path = Path().apply {
        moveTo(fromX, fromY)
        lineTo(toX, toY)
    }
    return dispatchGesture(
        provider,
        lease,
        path,
        durationMs,
        gestureBounds(fromX, fromY, toX, toY),
        expectedVisualRevision,
        isInputHeld,
    )
}

internal suspend fun dispatchAccessibilityDoubleClick(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilitySurfaceLease,
    x: Float,
    y: Float,
    gapMs: Long,
    expectedVisualRevision: Long?,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<AccessibilityGestureOutcome> {
    if (!x.isFinite() || !y.isFinite() || x < 0f || y < 0f) {
        return invalidGesture(provider.observationGeneration, "Double-click coordinates are invalid.")
    }
    if (!lease.bounds.contains(x, y)) {
        return invalidGesture(provider.observationGeneration, "Double-click coordinates are outside the leased surface.")
    }
    val safeGap = gapMs.coerceIn(40L, 400L)
    val firstStroke = GestureDescription.StrokeDescription(Path().apply { moveTo(x, y) }, 0L, CLICK_DURATION_MS)
    val secondStroke = GestureDescription.StrokeDescription(
        Path().apply { moveTo(x, y) },
        CLICK_DURATION_MS + safeGap,
        CLICK_DURATION_MS,
    )
    return dispatchGestureStrokes(
        provider,
        lease,
        listOf(firstStroke, secondStroke),
        gestureBounds(x, y, x, y),
        expectedVisualRevision,
        isInputHeld,
    )
}

internal suspend fun dispatchAccessibilityPath(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilitySurfaceLease,
    points: List<Pair<Float, Float>>,
    durationMs: Long,
    expectedVisualRevision: Long?,
    isInputHeld: () -> Boolean = { false },
): AccessibilityProviderResult<AccessibilityGestureOutcome> {
    if (points.size < 2 || durationMs !in 50L..10_000L || points.any { (x, y) -> !x.isFinite() || !y.isFinite() || x < 0f || y < 0f }) {
        return invalidGesture(provider.observationGeneration, "Path geometry or duration is invalid.")
    }
    if (points.any { (x, y) -> !lease.bounds.contains(x, y) }) {
        return invalidGesture(provider.observationGeneration, "Path points are outside the leased surface.")
    }
    val path = Path().apply {
        moveTo(points.first().first, points.first().second)
        points.drop(1).forEach { (x, y) -> lineTo(x, y) }
    }
    val minX = points.minOf { it.first }
    val minY = points.minOf { it.second }
    val maxX = points.maxOf { it.first }
    val maxY = points.maxOf { it.second }
    return dispatchGesture(
        provider,
        lease,
        path,
        durationMs,
        gestureBounds(minX, minY, maxX, maxY),
        expectedVisualRevision,
        isInputHeld,
    )
}

private suspend fun dispatchGesture(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilitySurfaceLease,
    path: Path,
    durationMs: Long,
    affectedBounds: TargetBounds,
    expectedVisualRevision: Long?,
    isInputHeld: () -> Boolean,
): AccessibilityProviderResult<AccessibilityGestureOutcome> = dispatchGestureStrokes(
    provider,
    lease,
    listOf(GestureDescription.StrokeDescription(path, 0L, durationMs)),
    affectedBounds,
    expectedVisualRevision,
    isInputHeld,
)

private suspend fun dispatchGestureStrokes(
    provider: PhoneControlAccessibilityProvider,
    lease: AccessibilitySurfaceLease,
    strokes: List<GestureDescription.StrokeDescription>,
    affectedBounds: TargetBounds,
    expectedVisualRevision: Long?,
    isInputHeld: () -> Boolean,
): AccessibilityProviderResult<AccessibilityGestureOutcome> {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R && lease.displayId != Display.DEFAULT_DISPLAY) {
        return AccessibilityProviderResult.Failure(
            code = "unsupported_display",
            message = "Gesture dispatch to this display is unavailable on this Android version.",
            retryable = false,
        )
    }
    val ownedEffect = OwnedAccessibilityEffect.begin()
    val completion = CompletableDeferred<GestureDispatchCompletion>()
    val platformAccepted = AtomicBoolean(false)
    try {
        val started = provider.onServiceMain { service ->
            provider.validateVisualRevision(expectedVisualRevision)?.let {
                return@onServiceMain it
            }
            provider.validateSurfaceMutation(
                lease,
                affectedBounds = affectedBounds,
            )?.let { return@onServiceMain it }
            val builder = GestureDescription.Builder()
            strokes.forEach(builder::addStroke)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) builder.setDisplayId(lease.displayId)
            val dispatch = dispatchAccessibilityActionGuarded(ownedEffect, isInputHeld) {
                service.dispatchGesture(
                    builder.build(),
                    object : AccessibilityService.GestureResultCallback() {
                        override fun onCompleted(gestureDescription: GestureDescription?) {
                            completion.complete(GestureDispatchCompletion.COMPLETED)
                            ownedEffect.close()
                        }

                        override fun onCancelled(gestureDescription: GestureDescription?) {
                            completion.complete(GestureDispatchCompletion.CANCELLED_AFTER_ACCEPTANCE)
                            ownedEffect.close()
                        }
                    },
                    null,
                )
            }
            val accepted = when (dispatch) {
                GuardedDispatchResult.Cancelled -> return@onServiceMain cancelledBeforeDispatch()
                GuardedDispatchResult.Held -> return@onServiceMain inputHeldBeforeDispatch()
                is GuardedDispatchResult.Dispatched -> dispatch.accepted
            }
            if (accepted) {
                platformAccepted.set(true)
                provider.invalidate("gesture_dispatch_accepted")
            }
            AccessibilityProviderResult.Success(accepted)
        }
        val accepted = when (started) {
            is AccessibilityProviderResult.Failure -> return started
            is AccessibilityProviderResult.Success -> started.value
        }
        if (!accepted) {
            return AccessibilityProviderResult.Success(
                gestureDispatchOutcome(
                    GestureDispatchCompletion.REJECTED_BEFORE_DISPATCH,
                    provider.observationGeneration,
                ),
            )
        }
        val finalState = withContext(NonCancellable) { completion.await() }
        return AccessibilityProviderResult.Success(
            gestureDispatchOutcome(finalState, provider.observationGeneration),
        )
    } finally {
        if (!platformAccepted.get()) ownedEffect.close()
    }
}

internal enum class GestureDispatchCompletion {
    REJECTED_BEFORE_DISPATCH,
    COMPLETED,
    CANCELLED_AFTER_ACCEPTANCE,
}

internal fun gestureDispatchOutcome(
    completion: GestureDispatchCompletion,
    generation: Long,
): AccessibilityGestureOutcome = when (completion) {
    GestureDispatchCompletion.REJECTED_BEFORE_DISPATCH -> AccessibilityGestureOutcome(
        code = "gesture_rejected",
        generation = generation,
        effect = EffectCertainty.PROVEN_NO_EFFECT,
        snapshotInvalidated = false,
    )
    GestureDispatchCompletion.COMPLETED -> AccessibilityGestureOutcome(
        code = "ok",
        generation = generation,
        effect = EffectCertainty.MAY_HAVE_OCCURRED,
        snapshotInvalidated = true,
    )
    GestureDispatchCompletion.CANCELLED_AFTER_ACCEPTANCE -> AccessibilityGestureOutcome(
        code = "gesture_cancelled",
        generation = generation,
        effect = EffectCertainty.MAY_HAVE_OCCURRED,
        snapshotInvalidated = true,
    )
}

internal fun invalidGesture(
    generation: Long,
    message: String,
): AccessibilityProviderResult<AccessibilityGestureOutcome> = AccessibilityProviderResult.Failure(
    code = "invalid_action",
    message = message,
    retryable = false,
)

private fun TargetBounds.contains(x: Float, y: Float): Boolean =
    x >= left && x <= right && y >= top && y <= bottom

private fun gestureBounds(fromX: Float, fromY: Float, toX: Float, toY: Float): TargetBounds {
    val left = floor(minOf(fromX, toX).toDouble()).toInt()
    val top = floor(minOf(fromY, toY).toDouble()).toInt()
    val right = ceil(maxOf(fromX, toX).toDouble()).toInt().coerceAtLeast(left + 1)
    val bottom = ceil(maxOf(fromY, toY).toDouble()).toInt().coerceAtLeast(top + 1)
    return TargetBounds(left, top, right, bottom)
}

private const val CLICK_DURATION_MS = 80L
