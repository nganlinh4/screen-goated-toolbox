package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import java.util.Base64
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.put

internal sealed interface ResolvedTargetVetOutcome {
    data object Allowed : ResolvedTargetVetOutcome
    data class Denied(val reason: String, val doubted: Boolean = true) : ResolvedTargetVetOutcome
    data class Stopped(val reason: String?) : ResolvedTargetVetOutcome
    data class Unavailable(val reason: String) : ResolvedTargetVetOutcome
}

internal sealed interface VetDecision {
    data object Proceed : VetDecision
    data class Stop(val reason: String) : VetDecision
    data class Block(val code: String, val reason: String) : VetDecision
}

/**
 * Shared fallback policy matching `native/control_core/src/session/project/vet/steps.rs:130-151`.
 */
internal fun resolveVetOutcome(
    outcome: ResolvedTargetVetOutcome,
    preVetAnswered: Boolean,
    changesState: Boolean,
): VetDecision = when (outcome) {
    ResolvedTargetVetOutcome.Allowed -> VetDecision.Proceed
    is ResolvedTargetVetOutcome.Stopped -> VetDecision.Stop(outcome.reason ?: "withdrawn")
    is ResolvedTargetVetOutcome.Denied -> VetDecision.Block("wrong_target", outcome.reason)
    is ResolvedTargetVetOutcome.Unavailable -> {
        if (preVetAnswered || !changesState) {
            VetDecision.Proceed
        } else {
            VetDecision.Block(
                "vet_unavailable",
                "Resolved target could not be verified: ${outcome.reason}",
            )
        }
    }
}

internal data class ActionExecutionContext(
    val goal: String = "",
    val frontTitle: String = "",
    val fromUrl: String? = null,
    val expectedApp: String? = null,
    val rejected: List<CoreRejectedTarget> = emptyList(),
    val preVetAnswered: Boolean = false,
    val changesState: Boolean = false,
    val resolvedDoubted: Boolean = false,
    val lastShown: CoreView? = null,
    val expectedVisualRevision: Long? = null,
    val boundTargetSteps: Set<Int> = emptySet(),
    val boundToSteps: Set<Int> = emptySet(),
    val boundLastShown: CoreView? = null,
    val boundVisualRevision: Long? = null,
) {
    fun forStep(index: Int, bound: Boolean = index in boundTargetSteps): ActionExecutionContext =
        if (bound && boundLastShown != null) {
            copy(
                lastShown = boundLastShown,
                expectedVisualRevision = boundVisualRevision ?: expectedVisualRevision,
            )
        } else {
            this
        }
}

internal data class WireTarget(
    val id: Int? = null,
    val name: String? = null,
    val point: Pair<Double, Double>? = null,
) {
    val isGiven: Boolean get() = id != null || !name.isNullOrBlank() || point != null
}

internal sealed interface TargetResolution {
    data class Hit(
        val nodeId: Int?,
        val pixelPoint: Pair<Int, Int>,
        val info: CoreResolvedTargetInfo,
        val needsVet: Boolean,
        val askedLabel: String,
    ) : TargetResolution

    data class Rejected(val reason: String) : TargetResolution
    data class Stale(val reason: String) : TargetResolution
    data class Missing(val reason: String) : TargetResolution
}

internal fun parseWireTarget(obj: JsonObject?): WireTarget {
    if (obj == null) return WireTarget()
    val pt = obj["point"].jsonArrayOrNull()?.let { pair ->
        val x = (pair.getOrNull(0) as? JsonPrimitive)?.doubleOrNull ?: return@let null
        val y = (pair.getOrNull(1) as? JsonPrimitive)?.doubleOrNull ?: return@let null
        x to y
    }
    return WireTarget(
        id = obj.intField("id"),
        name = obj.stringField("name"),
        point = pt,
    )
}

internal fun resolvePointerTarget(
    target: WireTarget,
    summaries: List<CoreControlSummary>,
    screen: CoreScreen,
    context: ActionExecutionContext,
    currentWindowId: Long?,
    currentWindowTitle: String?,
    currentGlance: ByteArray?,
): TargetResolution {
    val lastShown = context.lastShown
    val checksStaleness = target.id != null || target.name.isNullOrBlank()
    if (checksStaleness && lastShown != null && lastShown.glanceB64.isNotEmpty() && currentGlance != null) {
        val beforeGlance = runCatching { Base64.getDecoder().decode(lastShown.glanceB64) }.getOrNull()
        val place = target.point?.let { (x, y) -> x.toInt() to y.toInt() }
            ?: target.id?.let { id ->
                lastShown.snapshot.controls.firstOrNull { it.id == id }?.let { it.x to it.y }
            }
        if (beforeGlance != null && place != null && isStaleAgainst(
                prevWindow = lastShown.frontId.takeIf { it != 0L },
                curWindow = currentWindowId,
                prevTitle = lastShown.frontTitle.ifBlank { null },
                curTitle = currentWindowTitle?.ifBlank { null },
                beforeGlance = beforeGlance,
                afterGlance = currentGlance,
                place = place,
            )
        ) {
            return TargetResolution.Stale(
                "The screen changed since the last view; look again before using this target.",
            )
        }
    }

    target.id?.let { id ->
        val shownMatch = lastShown?.snapshot?.controls?.firstOrNull { it.id == id }
        val shownAgrees = shownMatch == null || byIdAgrees(
            targetName = target.name,
            targetPoint = target.point,
            ctrl = shownMatch,
            screen = lastShown.screen,
        )
        val liveMatch = if (shownAgrees) summaries.firstOrNull { it.id == id } else null
        if (liveMatch != null && byIdAgrees(target.name, target.point, liveMatch, screen)) {
            if (isSummaryRejected(context.fromUrl, liveMatch, context.rejected)) {
                return TargetResolution.Rejected("Target #$id (${liveMatch.name}) was previously rejected.")
            }
            val needsVet = target.name.isNullOrBlank() && liveMatch.name.isBlank()
            return TargetResolution.Hit(
                nodeId = liveMatch.id,
                pixelPoint = liveMatch.area.center(),
                info = liveMatch.toResolvedInfo("id"),
                needsVet = needsVet,
                askedLabel = target.name ?: "#$id",
            )
        }
    }

    target.name?.takeIf(String::isNotBlank)?.let { name ->
        val picked = pickControl(summaries, name, target.point)
        val candidates = when (picked) {
            is ControlPickResult.One -> listOf(picked.summary) to picked.likeness
            is ControlPickResult.Several -> picked.summaries to picked.likeness
            ControlPickResult.None -> emptyList<CoreControlSummary>() to 0.0
        }
        val (matches, likeness) = candidates
        val allowed = matches.filterNot { isSummaryRejected(context.fromUrl, it, context.rejected) }
        if (matches.isNotEmpty() && allowed.isEmpty()) {
            return TargetResolution.Rejected("All matches for '$name' were previously rejected.")
        }
        allowed.firstOrNull()?.let { chosen ->
            val singledOut = isOneOfSeveral(target.name, target.point, chosen, screen)
            val needsVet = likeness < 100.0 ||
                (matches.size > 1 && !singledOut) ||
                plainControlName(name) != plainControlName(chosen.name)
            return TargetResolution.Hit(
                nodeId = chosen.id,
                pixelPoint = chosen.area.center(),
                info = chosen.toResolvedInfo("name"),
                needsVet = needsVet,
                askedLabel = name,
            )
        }
    }

    target.point?.let { (xNorm, yNorm) ->
        if (isPointRejected(context.fromUrl, xNorm, yNorm, context.rejected)) {
            return TargetResolution.Rejected("Point (${xNorm.toInt()}, ${yNorm.toInt()}) was previously rejected.")
        }
        val (px, py) = screen.toPixels(xNorm, yNorm)
        val info = CoreResolvedTargetInfo(
            name = target.name.orEmpty(),
            kind = "point",
            area = CoreArea(px - 14, py - 14, 28, 28),
            method = "point",
            modelPoint = listOf(xNorm.toFloat(), yNorm.toFloat()),
        )
        return TargetResolution.Hit(
            nodeId = null,
            pixelPoint = px to py,
            info = info,
            needsVet = true,
            askedLabel = target.name ?: "point(${xNorm.toInt()}, ${yNorm.toInt()})",
        )
    }

    return TargetResolution.Missing(
        "Target ${target.name ?: target.id?.let { "#$it" } ?: "unspecified"} not found.",
    )
}

internal fun CoreControlSummary.toResolvedInfo(method: String): CoreResolvedTargetInfo =
    CoreResolvedTargetInfo(
        name = name,
        kind = kind,
        owner = owner,
        mark = mark,
        href = href,
        area = area,
        method = method,
        modelPoint = listOf(x.toFloat(), y.toFloat()),
    )

internal fun encodeVetResolvedTargetRequest(
    context: ActionExecutionContext,
    hit: TargetResolution.Hit,
    cropJpegB64: String? = null,
): ByteArray = buildJsonObject {
    put("goal", context.goal)
    put("context", "")
    put("front_title", context.frontTitle)
    context.fromUrl?.let { put("from_url", it) }
    put("asked_target", hit.askedLabel)
    put("resolved", controlCoreJson.encodeToJsonElement(CoreResolvedTargetInfo.serializer(), hit.info))
    put(
        "rejected_targets",
        JsonArray(
            context.rejected.map {
                controlCoreJson.encodeToJsonElement(CoreRejectedTarget.serializer(), it)
            },
        ),
    )
    if (!cropJpegB64.isNullOrEmpty()) put("crop_jpeg_b64", cropJpegB64)
    put("pre_vet_answered", context.preVetAnswered)
    put("changes_state", context.changesState)
    put("was_doubted", context.resolvedDoubted)
}.toString().toByteArray(Charsets.UTF_8)

internal fun decodeVetResolvedTargetEnvelope(raw: ByteArray?): ResolvedTargetVetOutcome {
    if (raw == null || raw.isEmpty()) {
        return ResolvedTargetVetOutcome.Unavailable("empty vet reply")
    }
    val root = runCatching {
        controlCoreJson.parseToJsonElement(raw.toString(Charsets.UTF_8)).jsonObjectOrNull()
    }.getOrNull() ?: return ResolvedTargetVetOutcome.Unavailable("malformed vet reply JSON")
    val ok = root.strictBooleanField("ok")
        ?: return ResolvedTargetVetOutcome.Unavailable("malformed vet envelope")
    if (!ok) {
        val code = root.stringField("code")
        val error = root.stringField("error")
        val detail = listOfNotNull(code, error).joinToString(": ").ifBlank { "vet check unavailable" }
        return ResolvedTargetVetOutcome.Unavailable(detail)
    }
    val result = root["result"].jsonObjectOrNull()
        ?: return ResolvedTargetVetOutcome.Unavailable("missing vet result object")
    return when (val kind = result.stringField("kind")) {
        "allowed" -> ResolvedTargetVetOutcome.Allowed
        "stopped" -> ResolvedTargetVetOutcome.Stopped(result.stringField("reason"))
        "denied" -> ResolvedTargetVetOutcome.Denied(
            reason = result.stringField("reason") ?: "Resolved target did not match the request.",
            doubted = result.strictBooleanField("doubted") ?: false,
        )
        else -> ResolvedTargetVetOutcome.Unavailable("unknown vet verdict kind '${kind.orEmpty()}'")
    }
}

/**
 * Matches a requested `app` constraint against a live Android window using only
 * exact package identity or a single unambiguous exact launcher-label resolution.
 * Arbitrary package suffixes and window-title substrings never authorize input.
 */
internal fun matchesExpectedApp(
    expectedApp: String,
    packageName: String?,
    installedApps: List<Pair<String, String>> = emptyList(),
): Boolean {
    val expectedNorm = expectedApp.trim().lowercase()
    if (expectedNorm.isEmpty()) return true
    val pkg = packageName?.trim()?.lowercase().orEmpty()
    if (pkg.isEmpty()) return false
    if (pkg == expectedNorm) return true
    val looksLikePackage = expectedNorm.contains('.') && !expectedNorm.contains(' ')
    if (looksLikePackage) return false
    val expectedPlain = plainControlName(expectedApp)
    if (expectedPlain.isEmpty()) return false
    val resolvedPackages = installedApps.mapNotNull { (label, installedPkg) ->
        val normPkg = installedPkg.trim().lowercase()
        if (normPkg.isEmpty()) return@mapNotNull null
        val exactLabel = label.trim().equals(expectedNorm, ignoreCase = true) ||
            plainControlName(label) == expectedPlain
        if (normPkg == expectedNorm || exactLabel) normPkg else null
    }.distinct()
    return resolvedPackages.size == 1 && resolvedPackages.single() == pkg
}

internal fun isEditableElement(el: AccessibilityElement): Boolean =
    el.role == "text_field" || "fill" in el.actions

/**
 * Positive evidence that [actual] is the exact same editor control as [expected]
 * across observations, rejecting any sibling field in the same window/package.
 */
internal fun matchesIntendedEditor(
    expected: AccessibilityElement,
    actual: AccessibilityElement,
): Boolean {
    if (!matchesExpectedTargetIdentity(expected.target, actual.target)) return false
    val expectedPkg = expected.packageName.ifBlank { expected.target.packageOrSurface }
    val actualPkg = actual.packageName.ifBlank { actual.target.packageOrSurface }
    if (expectedPkg.isBlank() || !expectedPkg.equals(actualPkg, ignoreCase = true)) return false
    if (actual.role != expected.role) return false
    if (actual.viewId != expected.viewId) return false
    if (expected.className != null && actual.className != expected.className) return false
    val expectedLabel = expected.label?.let(::plainControlName).orEmpty()
    val actualLabel = actual.label?.let(::plainControlName).orEmpty()
    if (expectedLabel != actualLabel) return false
    val expectedHint = expected.hint?.let(::plainControlName).orEmpty()
    val actualHint = actual.hint?.let(::plainControlName).orEmpty()
    return expectedHint == actualHint
}

/**
 * Checks whether two target identities denote the same live Accessibility node
 * across observation generations (ignoring transient generation/timestamp fields).
 */
internal fun matchesExpectedTargetIdentity(
    expected: PhoneControlTargetIdentity,
    actual: PhoneControlTargetIdentity,
): Boolean {
    if (actual.displayId != expected.displayId || actual.windowId != expected.windowId) return false
    if (expected.packageOrSurface.isBlank() ||
        !expected.packageOrSurface.equals(actual.packageOrSurface, ignoreCase = true)
    ) {
        return false
    }
    val expectedNode = expected.nodeOrDocumentIdentity.trim()
    val actualNode = actual.nodeOrDocumentIdentity.trim()
    return if (expectedNode.isNotEmpty() && actualNode.isNotEmpty()) {
        expectedNode == actualNode
    } else {
        actual.bounds == expected.bounds
    }
}

/**
 * Only genuine absence may be skipped on an optional step, matching Rust
 * `native/control_core/src/types/work.rs::Trouble::is_absence`.
 */
internal fun isOptionalSkippableAbsence(code: String?): Boolean = code in OPTIONAL_ABSENCE_CODES

private val OPTIONAL_ABSENCE_CODES = setOf(
    "missing_target",
    "target_missing",
    "target_not_appeared",
    "words_not_found",
    "empty_text",
    "no_matching_controls",
    "target_not_found",
)
