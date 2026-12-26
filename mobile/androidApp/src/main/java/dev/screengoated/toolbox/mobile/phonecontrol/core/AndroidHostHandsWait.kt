package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import kotlinx.serialization.json.JsonObject

/**
 * Target-aware and change-aware `wait_for` execution mirroring Windows
 * `src/overlay/computer_control/hands/work/wait.rs`.
 *
 * Returns `done` immediately upon early arrival or visual change, returns
 * `problem` (`target_not_appeared` or `no_visible_change`) on timeout so
 * dependent steps do not run, and aborts immediately as `stopped` on cancel.
 */
internal class AndroidHostHandsWait(
    private val eyes: AndroidHostEyes,
    private val platform: HandsPlatform,
    private val gestures: AndroidHostHandsGestures,
    private val isCancelled: (PhoneControlEffectOwner) -> Boolean,
    private val currentScreenProvider: () -> CoreScreen,
    private val pollIntervalMs: Long = DEFAULT_WAIT_POLL_MS,
    private val clockMs: () -> Long = System::currentTimeMillis,
) {
    suspend fun runWaitFor(
        action: JsonObject,
        target: WireTarget,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
    ): SingleStepOutcome {
        if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
        val seconds = (action.intField("seconds") ?: 1).coerceIn(0, MAX_WAIT_SECONDS)
        val limitMs = seconds * 1_000L
        val targetText = action.stringField("text")?.trim()?.takeIf(String::isNotEmpty)
        val isTargeted = target.id != null || !target.name.isNullOrBlank() || targetText != null
        return if (isTargeted) {
            waitForTarget(target, targetText, limitMs, seconds, owner, context)
        } else {
            waitForChange(limitMs, seconds, owner)
        }
    }

    private suspend fun waitForTarget(
        target: WireTarget,
        targetText: String?,
        limitMs: Long,
        seconds: Int,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
    ): SingleStepOutcome {
        val startedMs = clockMs()
        val label = target.name?.takeIf(String::isNotBlank)
            ?: targetText
            ?: target.id?.let { "#$it" }
            ?: "target"
        while (true) {
            if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
            if (isTargetPresent(target, targetText, context)) {
                val elapsed = (clockMs() - startedMs).coerceAtLeast(0L)
                return SingleStepOutcome(true, "ok", "$label appeared after ${elapsed}ms")
            }
            if (clockMs() - startedMs >= limitMs) {
                return SingleStepOutcome(
                    ok = false,
                    code = "target_not_appeared",
                    note = "$label did not appear within ${seconds}s.",
                )
            }
            if (!gestures.cancellableWait(pollIntervalMs, owner)) {
                return SingleStepOutcome(false, "stopped", "withdrawn")
            }
        }
    }

    private suspend fun waitForChange(
        limitMs: Long,
        seconds: Int,
        owner: PhoneControlEffectOwner,
    ): SingleStepOutcome {
        val startedMs = clockMs()
        val initialRevision = eyes.lastVisualRevision()
        val baselineGlance = runCatching { eyes.captureGlance() }.getOrNull()
        val baselineRevision = eyes.lastVisualRevision() ?: initialRevision
        while (clockMs() - startedMs < limitMs) {
            if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
            if (!gestures.cancellableWait(pollIntervalMs, owner)) {
                return SingleStepOutcome(false, "stopped", "withdrawn")
            }
            val nowGlance = runCatching { eyes.captureGlance() }.getOrNull()
            val nowRevision = eyes.lastVisualRevision()
            val revisionChanged = baselineRevision != null && nowRevision != null && nowRevision != baselineRevision
            val pixelsChanged = baselineGlance != null && nowGlance != null && glanceChanged(baselineGlance, nowGlance)
            if (revisionChanged || pixelsChanged) {
                val elapsed = (clockMs() - startedMs).coerceAtLeast(0L)
                return SingleStepOutcome(true, "ok", "screen changed after ${elapsed}ms")
            }
        }
        return if (isCancelled(owner)) {
            SingleStepOutcome(false, "stopped", "withdrawn")
        } else {
            SingleStepOutcome(
                ok = false,
                code = "no_visible_change",
                note = "No visible screen change occurred within ${seconds}s.",
            )
        }
    }

    private suspend fun isTargetPresent(
        target: WireTarget,
        targetText: String?,
        context: ActionExecutionContext,
    ): Boolean {
        val screen = currentScreenProvider()
        val obs = platform.observe()
        val front = obs?.windows?.firstOrNull { (it.active || it.focused) && !it.controllerOwned }
        val frontId = front?.id?.toLong()
        val summaries = obs?.let { eyes.buildControlSummaries(it, screen, frontId) }.orEmpty()

        if (target.id != null) {
            val match = summaries.firstOrNull { it.id == target.id }
            if (match != null &&
                byIdAgrees(target.name, target.point, match, screen) &&
                !isSummaryRejected(context.fromUrl, match, context.rejected)
            ) {
                return true
            }
            return false
        }

        val query = target.name?.takeIf(String::isNotBlank) ?: targetText ?: return false
        val picked = pickControl(summaries, query, target.point)
        val candidates = when (picked) {
            is ControlPickResult.One -> listOf(picked.summary)
            is ControlPickResult.Several -> picked.summaries
            ControlPickResult.None -> emptyList()
        }
        val rejectedIds = obs?.let {
            eyes.rejectedElementIds(it, screen, frontId, context.fromUrl, context.rejected)
        }.orEmpty()
        if (candidates.any { it.id !in rejectedIds }) {
            return true
        }
        if (obs != null && eyes.extractVisibleViewportText(obs, frontId, rejectedIds).contains(query, ignoreCase = true)) {
            return true
        }
        val visiblePage = runCatching {
            eyes.visibleViewportTextExcludingRejected(screen, context.fromUrl, context.rejected)
        }.getOrNull().orEmpty()
        return visiblePage.contains(query, ignoreCase = true)
    }

    private companion object {
        const val DEFAULT_WAIT_POLL_MS = 120L
        const val MAX_WAIT_SECONDS = 30
    }
}
