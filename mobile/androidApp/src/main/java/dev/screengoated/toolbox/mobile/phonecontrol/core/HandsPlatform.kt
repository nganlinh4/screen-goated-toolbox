package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.ExactReplacement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import kotlinx.serialization.json.JsonObject

internal enum class HandsEffectCertainty {
    VERIFIED,
    PROVEN_NO_EFFECT,
    UNCERTAIN,
    STALE,
    BLOCKED,
}

internal val STALE_ACCESSIBILITY_CODES = setOf("stale_target", "stale_frame")
internal val BLOCKED_ACCESSIBILITY_CODES = setOf(
    "os_owned_confirmation",
    "controller_surface_blocked",
    "password_field_blocked",
    "operation_cancelled",
    "surface_authority_unknown",
)

internal fun mapAccessibilityCertainty(
    code: String,
    effect: EffectCertainty,
): HandsEffectCertainty = when {
    effect == EffectCertainty.MAY_HAVE_OCCURRED -> HandsEffectCertainty.UNCERTAIN
    code in STALE_ACCESSIBILITY_CODES -> HandsEffectCertainty.STALE
    code in BLOCKED_ACCESSIBILITY_CODES -> HandsEffectCertainty.BLOCKED
    else -> when (effect) {
        EffectCertainty.VERIFIED -> HandsEffectCertainty.VERIFIED
        EffectCertainty.PROVEN_NO_EFFECT -> HandsEffectCertainty.PROVEN_NO_EFFECT
        EffectCertainty.MAY_HAVE_OCCURRED,
        EffectCertainty.UNKNOWN,
        -> HandsEffectCertainty.UNCERTAIN
    }
}

private fun defaultActionCertainty(
    ok: Boolean,
    code: String,
    verified: Boolean,
): HandsEffectCertainty = when {
    ok && verified -> HandsEffectCertainty.VERIFIED
    ok -> HandsEffectCertainty.UNCERTAIN
    code in STALE_ACCESSIBILITY_CODES -> HandsEffectCertainty.STALE
    code in BLOCKED_ACCESSIBILITY_CODES -> HandsEffectCertainty.BLOCKED
    else -> HandsEffectCertainty.UNCERTAIN
}

internal data class ShellCommandStatus(
    val ok: Boolean,
    val code: String,
    val message: String,
    val stdout: String = "",
    val stderr: String = "",
    val exitCode: Int? = null,
    val providerId: String? = null,
)

internal data class ActionOutcome(
    val ok: Boolean,
    val code: String,
    val message: String? = null,
    val verified: Boolean = false,
    val certainty: HandsEffectCertainty = defaultActionCertainty(ok, code, verified),
)

internal data class PlaybackPlayerState(
    val id: String,
    val playing: Boolean?,
)

/** Testable platform seam backing [AndroidHostHands], [AndroidHostHandsActions], and [AndroidHostHandsSystem]. */
internal interface HandsPlatform {
    fun modelToolsAllowed(): Boolean
    suspend fun observe(): AccessibilityObservation?
    suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome
    suspend fun tapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float,
        y: Float,
        holdMs: Long?,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long? = null,
    ): ActionOutcome
    suspend fun doubleTapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float,
        y: Float,
        gapMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long? = null,
    ): ActionOutcome = tapPoint(lease, x, y, null, owner, expectedVisualRevision)
    suspend fun movePath(
        lease: AccessibilitySurfaceLease,
        points: List<Pair<Float, Float>>,
        durationMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long? = null,
    ): ActionOutcome = if (points.size >= 2) {
        swipe(
            lease,
            points.first().first,
            points.first().second,
            points.last().first,
            points.last().second,
            durationMs,
            owner,
            expectedVisualRevision,
        )
    } else {
        ActionOutcome(false, "invalid_arguments", "move_path requires at least 2 points.")
    }
    suspend fun swipe(
        lease: AccessibilitySurfaceLease,
        fromX: Float,
        fromY: Float,
        toX: Float,
        toY: Float,
        durationMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long? = null,
    ): ActionOutcome
    suspend fun scrollNode(targetId: Int, forward: Boolean): Boolean
    suspend fun globalAction(lease: AccessibilitySurfaceLease, action: Int): ActionOutcome
    suspend fun typeText(text: String, replace: Boolean, expectedSurface: AndroidSurfaceIdentity? = null): ActionOutcome
    suspend fun typeText(
        text: String,
        replace: Boolean,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome = typeText(text, replace, expectedSurface)
    suspend fun sendKeys(keys: String, durationMs: Long, expectedSurface: AndroidSurfaceIdentity? = null): ActionOutcome
    suspend fun sendKeys(
        keys: String,
        durationMs: Long,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome = sendKeys(keys, durationMs, expectedSurface)
    fun openUrl(url: String): AndroidProviderResult
    fun openUrl(url: String, owner: PhoneControlEffectOwner?): AndroidProviderResult = openUrl(url)
    fun launchApp(name: String): AndroidProviderResult
    fun launchApp(name: String, owner: PhoneControlEffectOwner?): AndroidProviderResult = launchApp(name)
    fun listApps(): List<Pair<String, String>>
    suspend fun systemQuery(domain: String, query: String): AndroidProviderResult
    fun readFileText(path: String, maxChars: Int): AndroidProviderResult
    fun listFiles(
        path: String,
        kind: String?,
        extensions: Set<String>,
        sortBy: String,
        descending: Boolean,
        limit: Int,
    ): AndroidProviderResult = AndroidProviderResult.Failure("capability_unavailable", "File listing unavailable.")
    suspend fun exactReplaceFile(
        path: String,
        expectedSha256: String,
        replacements: List<ExactReplacement>,
        owner: PhoneControlEffectOwner,
    ): AndroidProviderResult = AndroidProviderResult.Failure("capability_unavailable", "Exact file edit unavailable.")
    fun saveArtifact(
        artifactId: String,
        path: String,
        overwrite: Boolean,
        owner: PhoneControlEffectOwner,
    ): AndroidProviderResult = AndroidProviderResult.Failure("capability_unavailable", "Artifact save unavailable.")
    fun readArtifact(artifactId: String): AndroidProviderResult =
        AndroidProviderResult.Failure("capability_unavailable", "Artifact store unavailable.")
    fun writeClipboard(text: String): AndroidProviderResult =
        AndroidProviderResult.Failure("capability_unavailable", "Clipboard write unavailable.")
    fun writeClipboard(text: String, owner: PhoneControlEffectOwner?): AndroidProviderResult = writeClipboard(text)
    suspend fun cdpHistory(direction: String): AndroidProviderResult =
        AndroidProviderResult.Failure("capability_unavailable", "No attached CDP tab.")
    suspend fun cdpEval(code: String): AndroidProviderResult =
        AndroidProviderResult.Failure("capability_unavailable", "No attached CDP tab.")
    suspend fun cdpDialog(accept: Boolean, promptText: String?): AndroidProviderResult =
        AndroidProviderResult.Failure("capability_unavailable", "No attached CDP tab.")
    suspend fun cdpUpload(selector: String, path: String): AndroidProviderResult =
        AndroidProviderResult.Failure("capability_unavailable", "No attached CDP tab.")
    suspend fun cdpWaitFor(selector: String, timeoutMs: Long): AndroidProviderResult =
        AndroidProviderResult.Failure("capability_unavailable", "No attached CDP tab.")
    /** Returns null when targeted per-player session inspection is unavailable on this platform. */
    fun targetablePlaybackPlayers(): List<PlaybackPlayerState>? = null
    /** Dispatches directly to an identified player session without sending global media keys. */
    fun controlTargetablePlayer(playerId: String, action: String): JsonObject? = null
    fun controlTargetablePlayer(
        playerId: String,
        action: String,
        owner: PhoneControlEffectOwner?,
    ): JsonObject? = controlTargetablePlayer(playerId, action)
    /** Returns observed global media playback activity, or null when AudioManager is unavailable. */
    fun isMusicActive(): Boolean? = null
    fun mediaAction(action: String, volumePercent: Int?): JsonObject
    fun mediaAction(action: String, volumePercent: Int?, owner: PhoneControlEffectOwner?): JsonObject =
        mediaAction(action, volumePercent)
    fun volumeAction(action: String, percent: Int?): JsonObject
    fun volumeAction(action: String, percent: Int?, owner: PhoneControlEffectOwner?): JsonObject =
        volumeAction(action, percent)
    fun openSettings(section: String): ActionOutcome
    fun openSettings(section: String, owner: PhoneControlEffectOwner?): ActionOutcome = openSettings(section)
    suspend fun cdpTabs(): JsonObject?
    suspend fun cdpSelectTab(query: String): ActionOutcome
    suspend fun cdpCloseTab(query: String?): ActionOutcome
    suspend fun cdpNavigate(url: String): ActionOutcome
    fun selectedShellProvider(): String?
    suspend fun runShell(source: String, timeoutMs: Long, owner: PhoneControlEffectOwner): ShellCommandStatus
}
