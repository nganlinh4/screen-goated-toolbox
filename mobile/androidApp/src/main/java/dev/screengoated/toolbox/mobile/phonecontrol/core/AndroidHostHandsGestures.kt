package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.surfaceLease
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

/**
 * Scroll, keep-scrolling, drag, multi-point path, and cancellable wait helpers
 * extracted from [AndroidHostHandsActions] to keep both files cohesive and small.
 */
internal class AndroidHostHandsGestures(
    private val platform: HandsPlatform,
    private val pipeline: AndroidHostHandsTargetPipeline,
    private val eyes: AndroidHostEyes,
    private val isCancelled: (PhoneControlEffectOwner) -> Boolean,
    private val isInputHeld: () -> Boolean,
    private val currentScreenProvider: () -> CoreScreen,
) {
    suspend fun keepScrolling(
        direction: String,
        speed: Int,
        owner: PhoneControlEffectOwner,
        firstVisualRevision: Long?,
    ): SingleStepOutcome {
        val intervalMs = (1_100L - speed.coerceIn(1, 10) * 90L).coerceIn(120L, 1_000L)
        var scrolls = 0
        var revision = firstVisualRevision
        while (true) {
            if (isCancelled(owner)) {
                return SingleStepOutcome(false, "stopped", "withdrawn")
            }
            val step = performScrollOutcome(direction, notches = 1, owner = owner, expectedVisualRevision = revision)
            if (!step.ok) {
                return when {
                    step.code == "stopped" || isCancelled(owner) -> SingleStepOutcome(false, "stopped", "withdrawn")
                    scrolls == 0 -> SingleStepOutcome(false, step.code, step.note ?: "Unable to scroll further.")
                    else -> SingleStepOutcome(true, "ok", "scrolled $scrolls times before reaching end")
                }
            }
            scrolls += 1
            revision = null
            if (!cancellableWait(intervalMs, owner)) {
                return SingleStepOutcome(false, "stopped", "withdrawn")
            }
        }
    }

    suspend fun scrollTo(
        words: String,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): SingleStepOutcome {
        val needle = words.trim().lowercase()
        if (needle.isEmpty()) return SingleStepOutcome(false, "invalid_arguments", "scroll_to requires words.")
        repeat(MAX_SCROLL_TO_STEPS) {
            if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
            val page = eyes.pageText()
            if (page.visible.lowercase().contains(needle)) {
                return SingleStepOutcome(true, "ok", "target text is now visible in viewport")
            }
            val step = performScrollOutcome("down", notches = 1, owner = owner, expectedVisualRevision = expectedVisualRevision)
            if (!step.ok) {
                return if (step.code == "stopped" || isCancelled(owner)) {
                    SingleStepOutcome(false, "stopped", "withdrawn")
                } else {
                    SingleStepOutcome(false, step.code, step.note ?: "unable to scroll container further")
                }
            }
            if (!cancellableWait(SCROLL_SETTLE_MS, owner)) {
                return SingleStepOutcome(false, "stopped", "withdrawn")
            }
        }
        return if (eyes.pageText().visible.lowercase().contains(needle)) {
            SingleStepOutcome(true, "ok", "target text is now visible in viewport")
        } else {
            SingleStepOutcome(false, "words_not_found", "Could not bring '$words' into view after $MAX_SCROLL_TO_STEPS scrolls.")
        }
    }

    suspend fun performScrollOutcome(
        direction: String,
        notches: Int,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): SingleStepOutcome {
        if (awaitInputReadyStatus(owner) == InputReadiness.CANCELLED) {
            return SingleStepOutcome(false, "stopped", "withdrawn")
        }
        var obs: AccessibilityObservation = platform.observe()
            ?: return SingleStepOutcome(false, "scroll_failed", "Accessibility unavailable.")
        val initialFront = selectForegroundWindow(obs)
        val forward = direction == "down" || direction == "right"
        var scrollable = obs.elements.firstOrNull { el ->
            el.visible && !el.controllerOwned && (
                "scroll_forward" in el.actions || "scroll_backward" in el.actions || el.role == "scroll_container"
                )
        }
        if (scrollable != null) {
            var moved = false
            repeat(notches.coerceIn(1, 5)) {
                when (awaitInputReadyStatus(owner)) {
                    InputReadiness.CANCELLED -> return SingleStepOutcome(false, "stopped", "withdrawn")
                    InputReadiness.READY -> Unit
                    InputReadiness.RESUMED_AFTER_HOLD -> {
                        val freshObs = platform.observe()
                            ?: return SingleStepOutcome(false, "stale_target", "Screen unavailable when resuming scroll after hold.")
                        obs = freshObs
                        val targetBefore = scrollable ?: return SingleStepOutcome(false, "stale_target", "Scroll container unavailable.")
                        scrollable = revalidateScrollContainer(targetBefore, freshObs)
                            ?: return SingleStepOutcome(false, "stale_target", "Scroll container changed or disappeared while input was held.")
                    }
                }
                if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
                val current = scrollable ?: return SingleStepOutcome(false, "stale_target", "Scroll container unavailable.")
                if (platform.scrollNode(current.id, forward)) moved = true
            }
            if (moved) return SingleStepOutcome(true, "ok", null)
        }
        when (awaitInputReadyStatus(owner)) {
            InputReadiness.CANCELLED -> return SingleStepOutcome(false, "stopped", "withdrawn")
            InputReadiness.READY -> Unit
            InputReadiness.RESUMED_AFTER_HOLD -> {
                val freshObs = platform.observe()
                    ?: return SingleStepOutcome(false, "stale_target", "Screen unavailable when resuming scroll swipe after hold.")
                val freshFront = selectForegroundWindow(freshObs)
                if (initialFront != null && (
                        freshFront == null ||
                            freshFront.id != initialFront.id ||
                            freshFront.displayId != initialFront.displayId ||
                            freshFront.packageName != initialFront.packageName
                        )
                ) {
                    return SingleStepOutcome(false, "stale_target", "Foreground window changed while input was held.")
                }
                obs = freshObs
            }
        }
        val front = selectForegroundWindow(obs) ?: return SingleStepOutcome(false, "surface_unavailable", "No foreground window.")
        val lease = front.surfaceLease(obs.generation) ?: return SingleStepOutcome(false, "stale_target", "No surface lease.")
        val b = lease.bounds
        val cx = (b.left + b.right) / 2f
        val cy = (b.top + b.bottom) / 2f
        val dy = ((b.bottom - b.top) * 0.28f).coerceAtLeast(80f)
        val dx = ((b.right - b.left) * 0.28f).coerceAtLeast(80f)
        val (fx, fy, tx, ty) = when (direction) {
            "up" -> listOf(cx, cy - dy, cx, cy + dy)
            "left" -> listOf(cx - dx, cy, cx + dx, cy)
            "right" -> listOf(cx + dx, cy, cx - dx, cy)
            else -> listOf(cx, cy + dy, cx, cy - dy)
        }
        if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
        val res = platform.swipe(lease, fx, fy, tx, ty, 280L, owner, expectedVisualRevision)
        return if (res.code == "operation_cancelled" || isCancelled(owner)) {
            SingleStepOutcome(false, "stopped", "withdrawn")
        } else {
            SingleStepOutcome(res.ok, if (res.ok) "ok" else res.code.ifBlank { "scroll_failed" }, res.message)
        }
    }

    suspend fun drag(
        fromTarget: WireTarget,
        toTarget: WireTarget,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
        toContext: ActionExecutionContext = context,
    ): SingleStepOutcome {
        pipeline.checkExpectedApp(context.expectedApp)?.let { return it }
        val obs = platform.observe()
            ?: return SingleStepOutcome(false, "capability_unavailable", "Accessibility unavailable.")
        val glanceCache = pipeline.newGlanceCache()
        var startBundle = when (
            val resolved = pipeline.resolveAndVet(
                target = fromTarget,
                context = context,
                resolvedTargets = resolvedTargets,
                obsOverride = obs,
                requireObservation = true,
                glanceCache = glanceCache,
            )
        ) {
            is PointerResolveOutcome.Ready -> resolved.bundle
            is PointerResolveOutcome.Failed -> return resolved.outcome
        }
        var endBundle = when (
            val resolved = pipeline.resolveAndVet(
                target = toTarget,
                context = toContext,
                resolvedTargets = resolvedTargets,
                obsOverride = obs,
                requireObservation = true,
                glanceCache = glanceCache,
            )
        ) {
            is PointerResolveOutcome.Ready -> resolved.bundle
            is PointerResolveOutcome.Failed -> return resolved.outcome
        }
        when (awaitInputReadyStatus(owner)) {
            InputReadiness.CANCELLED -> return SingleStepOutcome(false, "stopped", "withdrawn", startBundle.hit.info)
            InputReadiness.READY -> Unit
            InputReadiness.RESUMED_AFTER_HOLD -> {
                pipeline.checkExpectedApp(context.expectedApp)?.let { return it }
                val freshObs = platform.observe()
                    ?: return SingleStepOutcome(false, "stale_target", "Screen unavailable when resuming drag after hold.", startBundle.hit.info)
                val freshGlance = pipeline.newGlanceCache()
                startBundle = when (
                    val reval = pipeline.revalidateAfterHold(startBundle, fromTarget, context, freshObs, freshGlance)
                ) {
                    is PointerResolveOutcome.Ready -> reval.bundle
                    is PointerResolveOutcome.Failed -> return reval.outcome
                }
                endBundle = when (
                    val reval = pipeline.revalidateAfterHold(endBundle, toTarget, toContext, freshObs, freshGlance)
                ) {
                    is PointerResolveOutcome.Ready -> reval.bundle
                    is PointerResolveOutcome.Failed -> return reval.outcome
                }
            }
        }
        if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn", startBundle.hit.info)
        val lease = startBundle.lease
            ?: return SingleStepOutcome(false, "stale_target", "No surface lease.", startBundle.hit.info)
        val res = platform.swipe(
            lease,
            startBundle.hit.pixelPoint.first.toFloat(), startBundle.hit.pixelPoint.second.toFloat(),
            endBundle.hit.pixelPoint.first.toFloat(), endBundle.hit.pixelPoint.second.toFloat(),
            450L,
            owner,
            context.expectedVisualRevision,
        )
        return if (res.code == "operation_cancelled" || isCancelled(owner)) {
            SingleStepOutcome(false, "stopped", "withdrawn", startBundle.hit.info)
        } else {
            SingleStepOutcome(res.ok, res.code, res.message, startBundle.hit.info)
        }
    }

    private fun revalidateScrollContainer(
        before: AccessibilityElement,
        obs: AccessibilityObservation,
    ): AccessibilityElement? {
        val front = selectForegroundWindow(obs) ?: return null
        if (before.target.windowId != front.id.toLong() || before.target.displayId != front.displayId) {
            return null
        }
        val candidates = obs.elements.filter { el ->
            el.visible && !el.controllerOwned &&
                el.target.windowId == front.id.toLong() &&
                el.target.displayId == front.displayId &&
                ("scroll_forward" in el.actions || "scroll_backward" in el.actions || el.role == "scroll_container")
        }
        return candidates.singleOrNull { matchesExpectedTargetIdentity(before.target, it.target) }
    }

    suspend fun movePath(
        action: JsonObject,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): SingleStepOutcome {
        val points = action["points"].jsonArrayOrNull().orEmpty().mapNotNull { entry ->
            val pair = entry.jsonArrayOrNull() ?: return@mapNotNull null
            if (pair.size < 2) return@mapNotNull null
            val px = (pair[0] as? JsonPrimitive)?.doubleOrNull ?: return@mapNotNull null
            val py = (pair[1] as? JsonPrimitive)?.doubleOrNull ?: return@mapNotNull null
            px to py
        }
        if (points.size < 2) return SingleStepOutcome(false, "invalid_arguments", "move_path requires at least 2 points.")
        if (!awaitInputReady(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
        val screen = currentScreenProvider()
        val obs = platform.observe() ?: return SingleStepOutcome(false, "capability_unavailable", "Accessibility unavailable.")
        val front = obs.windows.firstOrNull { (it.active || it.focused) && !it.controllerOwned }
            ?: return SingleStepOutcome(false, "surface_unavailable", "No foreground window.")
        val lease = front.surfaceLease(obs.generation) ?: return SingleStepOutcome(false, "stale_target", "No surface lease.")
        val pixelPoints = points.map { (x, y) ->
            screen.toPixels(x, y).let { (px, py) -> px.toFloat() to py.toFloat() }
        }
        val durationMs = action.longField("duration_ms") ?: 450L
        if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
        val res = platform.movePath(lease, pixelPoints, durationMs, owner, expectedVisualRevision)
        return SingleStepOutcome(res.ok, res.code, res.message)
    }

    suspend fun awaitInputReady(owner: PhoneControlEffectOwner): Boolean =
        awaitInputReadyStatus(owner) != InputReadiness.CANCELLED

    suspend fun awaitInputReadyStatus(owner: PhoneControlEffectOwner): InputReadiness =
        awaitInputReadyStatusLoop(isCancelled = { isCancelled(owner) }, isInputHeld = isInputHeld)

    suspend fun cancellableWait(durationMs: Long, owner: PhoneControlEffectOwner): Boolean {
        var remaining = durationMs.coerceAtLeast(0L)
        while (remaining > 0L) {
            if (isCancelled(owner)) return false
            val slice = remaining.coerceAtMost(WAIT_POLL_MS)
            delay(slice)
            remaining -= slice
        }
        return !isCancelled(owner)
    }

    private companion object {
        const val SCROLL_SETTLE_MS = 220L
        const val WAIT_POLL_MS = 25L
        const val MAX_SCROLL_TO_STEPS = 12
    }
}

internal enum class InputReadiness {
    READY,
    RESUMED_AFTER_HOLD,
    CANCELLED,
}

internal suspend fun awaitInputReadyLoop(
    isCancelled: () -> Boolean,
    isInputHeld: () -> Boolean,
): Boolean = awaitInputReadyStatusLoop(isCancelled, isInputHeld) != InputReadiness.CANCELLED

internal suspend fun awaitInputReadyStatusLoop(
    isCancelled: () -> Boolean,
    isInputHeld: () -> Boolean,
): InputReadiness {
    var paused = false
    while (true) {
        if (isCancelled()) return InputReadiness.CANCELLED
        if (!isInputHeld()) {
            return if (paused) InputReadiness.RESUMED_AFTER_HOLD else InputReadiness.READY
        }
        paused = true
        delay(INPUT_HOLD_POLL_MS)
    }
}

private const val INPUT_HOLD_POLL_MS = 25L

internal data class SingleStepOutcome(
    val ok: Boolean,
    val code: String,
    val note: String?,
    val resolved: CoreResolvedTargetInfo? = null,
    val newTab: Boolean = false,
)
