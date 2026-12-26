package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.surfaceLease

internal data class ResolvedPointerBundle(
    val obs: AccessibilityObservation?,
    val front: AccessibilityWindowSnapshot?,
    val lease: AccessibilitySurfaceLease?,
    val hit: TargetResolution.Hit,
    val targetElement: AccessibilityElement?,
    val expectedEditor: AccessibilityElement?,
    val preClickFocusedEditors: List<AccessibilityElement>,
)

internal sealed interface PointerResolveOutcome {
    data class Ready(val bundle: ResolvedPointerBundle) : PointerResolveOutcome
    data class Failed(val outcome: SingleStepOutcome) : PointerResolveOutcome
}

internal class GlanceCache(private val eyes: AndroidHostEyes) {
    private var captured = false
    private var bytes: ByteArray? = null

    suspend fun getIfNeeded(context: ActionExecutionContext, target: WireTarget): ByteArray? {
        val needed = context.lastShown != null && (target.id != null || target.name.isNullOrBlank())
        if (!needed) return null
        if (!captured) {
            bytes = runCatching { eyes.captureGlance() }.getOrNull()
            captured = true
        }
        return bytes
    }
}

/**
 * Shared target resolution, freshness (`isStaleAgainst`), rejection, vetting,
 * and post-hold revalidation pipeline reused by click, toggle, targeted type,
 * and both endpoints of drag.
 */
internal class AndroidHostHandsTargetPipeline(
    private val eyes: AndroidHostEyes,
    private val platform: HandsPlatform,
    private val vetResolvedTarget: (ByteArray) -> ResolvedTargetVetOutcome,
    private val currentScreenProvider: () -> CoreScreen,
) {
    fun newGlanceCache(): GlanceCache = GlanceCache(eyes)

    suspend fun checkExpectedApp(expectedApp: String?): SingleStepOutcome? =
        when (val check = verifyTargetAppAndEditor(platform, expectedApp, checkFocusedField = false)) {
            is TargetAppCheck.Mismatch -> SingleStepOutcome(false, check.code, check.reason)
            is TargetAppCheck.Ok -> null
        }

    suspend fun resolveAndVet(
        target: WireTarget,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
        obsOverride: AccessibilityObservation? = null,
        requireObservation: Boolean = false,
        glanceCache: GlanceCache = newGlanceCache(),
        recordTarget: Boolean = true,
    ): PointerResolveOutcome {
        val obs = obsOverride ?: platform.observe()
        if (requireObservation && obs == null) {
            return PointerResolveOutcome.Failed(
                SingleStepOutcome(false, "capability_unavailable", "Accessibility unavailable."),
            )
        }
        val front = obs?.let(::selectForegroundWindow)
        if (requireObservation && front == null) {
            return PointerResolveOutcome.Failed(
                SingleStepOutcome(false, "surface_unavailable", "No foreground window."),
            )
        }
        val lease = if (obs != null && front != null) front.surfaceLease(obs.generation) else null
        if (requireObservation && lease == null) {
            return PointerResolveOutcome.Failed(
                SingleStepOutcome(false, "stale_target", "No surface lease."),
            )
        }
        val screen = context.lastShown?.screen ?: currentScreenProvider()
        val summaries = obs?.let { eyes.buildControlSummaries(it, screen, front?.id?.toLong()) }.orEmpty()
        val currentGlance = glanceCache.getIfNeeded(context, target)
        val resolution = resolvePointerTarget(
            target = target,
            summaries = summaries,
            screen = screen,
            context = context,
            currentWindowId = front?.id?.toLong(),
            currentWindowTitle = front?.title?.takeIf(String::isNotBlank) ?: front?.packageName,
            currentGlance = currentGlance,
        )
        val hit = when (resolution) {
            is TargetResolution.Stale ->
                return PointerResolveOutcome.Failed(SingleStepOutcome(false, "stale_target", resolution.reason))
            is TargetResolution.Rejected ->
                return PointerResolveOutcome.Failed(SingleStepOutcome(false, "target_rejected", resolution.reason))
            is TargetResolution.Missing ->
                return PointerResolveOutcome.Failed(SingleStepOutcome(false, "target_missing", resolution.reason))
            is TargetResolution.Hit -> resolution
        }
        if (recordTarget) resolvedTargets.add(hit.info)
        vetHit(context, hit)?.let { return PointerResolveOutcome.Failed(it) }
        return PointerResolveOutcome.Ready(buildBundle(obs, front, lease, hit))
    }

    suspend fun revalidateAfterHold(
        original: ResolvedPointerBundle,
        target: WireTarget,
        context: ActionExecutionContext,
        obsOverride: AccessibilityObservation? = null,
        glanceCache: GlanceCache = newGlanceCache(),
    ): PointerResolveOutcome {
        val obs = obsOverride ?: platform.observe()
            ?: return PointerResolveOutcome.Failed(
                SingleStepOutcome(false, "stale_target", "Screen unavailable when resuming after hold.", original.hit.info),
            )
        val front = selectForegroundWindow(obs)
            ?: return PointerResolveOutcome.Failed(
                SingleStepOutcome(false, "stale_target", "No foreground window when resuming after hold.", original.hit.info),
            )
        val lease = front.surfaceLease(obs.generation)
            ?: return PointerResolveOutcome.Failed(
                SingleStepOutcome(false, "surface_unavailable", "No foreground surface lease when resuming after hold.", original.hit.info),
            )
        val screen = context.lastShown?.screen ?: currentScreenProvider()
        val summaries = eyes.buildControlSummaries(obs, screen, front.id.toLong())
        val currentGlance = glanceCache.getIfNeeded(context, target)
        val resolution = resolvePointerTarget(
            target = target,
            summaries = summaries,
            screen = screen,
            context = context,
            currentWindowId = front.id.toLong(),
            currentWindowTitle = front.title?.takeIf(String::isNotBlank) ?: front.packageName,
            currentGlance = currentGlance,
        )
        val hit = when (resolution) {
            is TargetResolution.Stale ->
                return PointerResolveOutcome.Failed(SingleStepOutcome(false, "stale_target", resolution.reason, original.hit.info))
            is TargetResolution.Rejected ->
                return PointerResolveOutcome.Failed(SingleStepOutcome(false, "target_rejected", resolution.reason, original.hit.info))
            is TargetResolution.Missing ->
                return PointerResolveOutcome.Failed(SingleStepOutcome(false, "target_missing", resolution.reason, original.hit.info))
            is TargetResolution.Hit -> resolution
        }
        val refreshed = buildBundle(obs, front, lease, hit)
        if (original.hit.nodeId != null) {
            val sameNode = refreshed.hit.nodeId == original.hit.nodeId
            val origEl = original.targetElement
            val sameIdentity = origEl == null || (
                refreshed.targetElement != null &&
                    matchesExpectedTargetIdentity(origEl.target, refreshed.targetElement.target)
                )
            if (!sameNode || !sameIdentity) {
                return PointerResolveOutcome.Failed(
                    SingleStepOutcome(false, "stale_target", "Target changed while input was held.", original.hit.info),
                )
            }
        }
        if (refreshed.hit.needsVet && !original.hit.needsVet) {
            vetHit(context, refreshed.hit)?.let { return PointerResolveOutcome.Failed(it) }
        }
        return PointerResolveOutcome.Ready(refreshed)
    }

    private fun buildBundle(
        obs: AccessibilityObservation?,
        front: AccessibilityWindowSnapshot?,
        lease: AccessibilitySurfaceLease?,
        hit: TargetResolution.Hit,
    ): ResolvedPointerBundle {
        val targetEl = hit.nodeId?.let { id -> obs?.elements?.firstOrNull { it.id == id } }
        val expectedEditor = targetEl?.takeIf(::isEditableElement)
            ?: if (hit.nodeId == null) findEditableAtPoint(obs, hit.pixelPoint) else null
        val preClickFocusedEditors = obs?.elements?.filter { el ->
            el.focused && el.enabled && el.visible && !el.controllerOwned && isEditableElement(el)
        }.orEmpty()
        return ResolvedPointerBundle(
            obs = obs,
            front = front,
            lease = lease,
            hit = hit,
            targetElement = targetEl,
            expectedEditor = expectedEditor,
            preClickFocusedEditors = preClickFocusedEditors,
        )
    }

    private fun vetHit(
        context: ActionExecutionContext,
        hit: TargetResolution.Hit,
    ): SingleStepOutcome? {
        if (!hit.needsVet) return null
        val reqBytes = encodeVetResolvedTargetRequest(context, hit)
        val outcome = try {
            vetResolvedTarget(reqBytes)
        } catch (error: Throwable) {
            ResolvedTargetVetOutcome.Unavailable(error.message ?: error.javaClass.simpleName)
        }
        return when (val decision = resolveVetOutcome(outcome, context.preVetAnswered, context.changesState)) {
            VetDecision.Proceed -> null
            is VetDecision.Stop -> SingleStepOutcome(false, "stopped", decision.reason, hit.info)
            is VetDecision.Block -> SingleStepOutcome(false, decision.code, decision.reason, hit.info)
        }
    }
}
