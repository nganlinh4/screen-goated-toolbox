package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.ExactReplacement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

internal class FakeEyesPlatform(
    var observation: AccessibilityObservation?,
    private val cdpPage: CdpPageSnapshot? = null,
    private val groundedHit: GroundedHit? = null,
    private val capturedScreen: CoreScreen? = null,
    private val capturedRevision: Long? = 1L,
    private val onCapture: (() -> EyesCapturedFrame)? = null,
) : EyesPlatform {
    override fun activeScreen(): CoreScreen = CoreScreen(CoreArea(0, 0, 1080, 2400), 1, 1)
    override suspend fun observeAccessibility(): AccessibilityObservation? = observation
    override suspend fun captureCleanFrame(): EyesCapturedFrame =
        onCapture?.invoke() ?: EyesCapturedFrame(
            capturedScreen ?: activeScreen(),
            byteArrayOf(1, 2, 3),
            ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT),
            visualRevision = capturedRevision,
        )
    override suspend fun cropFrame(screen: CoreScreen, boxNorm: DoubleArray): ByteArray = byteArrayOf(4, 5)
    override suspend fun readCdpPage(): CdpPageSnapshot? = cdpPage
    override suspend fun cdpTabs(): List<CoreTabSummary> = emptyList()
    override suspend fun groundTarget(name: String, context: String): GroundedHit? = groundedHit
    override fun mediaSummary(): String? = null
}

internal class FakeHandsPlatform(
    var observation: AccessibilityObservation? = null,
    var allowed: Boolean = true,
    private val shellProvider: String? = null,
    private val shellResult: ShellCommandStatus = ShellCommandStatus(
        ok = false,
        code = "capability_unavailable",
        message = "Shell execution requires SGT Bridge, Shizuku, or root. Standard authority has no shell provider.",
    ),
    private val onScroll: (Int, Boolean) -> Boolean = { _, _ -> false },
) : HandsPlatform {
    val openedUrls = mutableListOf<String>()
    val clickedNodes = mutableListOf<Int>()
    val toggledNodes = mutableListOf<Int>()
    val tapVisualRevisions = mutableListOf<Long?>()
    val doubleTaps = mutableListOf<Triple<Float, Float, Long>>()
    val movedPaths = mutableListOf<List<Pair<Float, Float>>>()
    val swipeVisualRevisions = mutableListOf<Long?>()
    val mediaActions = mutableListOf<String>()
    val targetedPlaybackActions = mutableListOf<Pair<String, String>>()
    var musicActive: Boolean? = false
    var targetablePlayersProvider: (() -> List<PlaybackPlayerState>?)? = null
    var onTargetableControl: ((String, String) -> JsonObject?)? = null
    var onMediaDispatch: ((String, Int?) -> JsonObject)? = null
    val typedCalls = mutableListOf<Triple<String, Boolean, AndroidSurfaceIdentity?>>()
    val sentKeys = mutableListOf<Triple<String, Long, AndroidSurfaceIdentity?>>()
    val clipboardWrites = mutableListOf<String>()
    val systemSideEffects = mutableListOf<String>()
    val launchedApps = mutableListOf<String>()
    var onTypeText: ((String, Boolean, AndroidSurfaceIdentity?) -> ActionOutcome)? = null
    private val defaultActNode: (Int, AccessibilityActionVerb) -> ActionOutcome = { _, _ ->
        ActionOutcome(true, "ok", verified = true)
    }
    private var actNodeHandler: ((Int, AccessibilityActionVerb) -> ActionOutcome)? = null

    fun setActNodeHandler(handler: (Int, AccessibilityActionVerb) -> ActionOutcome) {
        actNodeHandler = handler
    }

    override fun modelToolsAllowed(): Boolean = allowed
    override suspend fun observe(): AccessibilityObservation? = observation
    override suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome {
        clickedNodes += targetId
        if (verb == AccessibilityActionVerb.TOGGLE) toggledNodes += targetId
        return (actNodeHandler ?: defaultActNode)(targetId, verb)
    }
    override suspend fun tapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float,
        y: Float,
        holdMs: Long?,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        tapVisualRevisions += expectedVisualRevision
        return ActionOutcome(true, "ok")
    }
    override suspend fun doubleTapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float,
        y: Float,
        gapMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        doubleTaps += Triple(x, y, gapMs)
        return ActionOutcome(true, "ok")
    }
    override suspend fun movePath(
        lease: AccessibilitySurfaceLease,
        points: List<Pair<Float, Float>>,
        durationMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        movedPaths += points
        return ActionOutcome(true, "ok")
    }
    override suspend fun swipe(
        lease: AccessibilitySurfaceLease,
        fromX: Float,
        fromY: Float,
        toX: Float,
        toY: Float,
        durationMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        swipeVisualRevisions += expectedVisualRevision
        return ActionOutcome(true, "ok")
    }
    override suspend fun scrollNode(targetId: Int, forward: Boolean): Boolean = onScroll(targetId, forward)
    override suspend fun globalAction(lease: AccessibilitySurfaceLease, action: Int): ActionOutcome =
        ActionOutcome(true, "ok")
    override suspend fun typeText(
        text: String,
        replace: Boolean,
        expectedSurface: AndroidSurfaceIdentity?,
    ): ActionOutcome {
        typedCalls += Triple(text, replace, expectedSurface)
        return onTypeText?.invoke(text, replace, expectedSurface) ?: ActionOutcome(true, "ok")
    }
    override suspend fun sendKeys(
        keys: String,
        durationMs: Long,
        expectedSurface: AndroidSurfaceIdentity?,
    ): ActionOutcome {
        sentKeys += Triple(keys, durationMs, expectedSurface)
        return ActionOutcome(true, "ok")
    }
    override fun openUrl(url: String): AndroidProviderResult {
        openedUrls += url
        return AndroidProviderResult.Success(buildJsonObject { put("opened_url", url) })
    }
    override fun launchApp(name: String): AndroidProviderResult {
        launchedApps += name
        return AndroidProviderResult.Success(buildJsonObject { put("package", name) })
    }
    override fun listApps(): List<Pair<String, String>> = listOf("Settings" to "com.android.settings")
    override suspend fun systemQuery(domain: String, query: String): AndroidProviderResult =
        AndroidProviderResult.Success(buildJsonObject { put("domain", domain) })
    override fun readFileText(path: String, maxChars: Int): AndroidProviderResult =
        AndroidProviderResult.Success(buildJsonObject { put("path", path); put("text", "hi") })
    override fun listFiles(path: String, kind: String?, extensions: Set<String>, sortBy: String, descending: Boolean, limit: Int): AndroidProviderResult {
        systemSideEffects += "list_files:$path"
        return AndroidProviderResult.Success(buildJsonObject { put("path", path) })
    }
    override suspend fun exactReplaceFile(path: String, expectedSha256: String, replacements: List<ExactReplacement>, owner: PhoneControlEffectOwner): AndroidProviderResult {
        systemSideEffects += "exact_edit:$path"
        return AndroidProviderResult.Success(buildJsonObject { put("path", path) })
    }
    override fun saveArtifact(artifactId: String, path: String, overwrite: Boolean, owner: PhoneControlEffectOwner): AndroidProviderResult {
        systemSideEffects += "save_artifact:$artifactId:$path"
        return AndroidProviderResult.Success(buildJsonObject { put("path", path) })
    }
    override fun readArtifact(artifactId: String): AndroidProviderResult {
        systemSideEffects += "read_artifact:$artifactId"
        return AndroidProviderResult.Success(buildJsonObject { put("id", artifactId) })
    }
    override fun writeClipboard(text: String): AndroidProviderResult {
        clipboardWrites += text
        return AndroidProviderResult.Success(buildJsonObject { put("chars", text.length) })
    }
    override suspend fun cdpHistory(direction: String): AndroidProviderResult {
        systemSideEffects += "browser_history:$direction"
        return AndroidProviderResult.Success(buildJsonObject { put("direction", direction) })
    }
    override suspend fun cdpEval(code: String): AndroidProviderResult {
        systemSideEffects += "browser_eval:$code"
        return AndroidProviderResult.Success(buildJsonObject { put("ok", true) })
    }
    override suspend fun cdpDialog(accept: Boolean, promptText: String?): AndroidProviderResult {
        systemSideEffects += "browser_dialog:$accept"
        return AndroidProviderResult.Success(buildJsonObject { put("accepted", accept) })
    }
    override suspend fun cdpUpload(selector: String, path: String): AndroidProviderResult {
        systemSideEffects += "browser_upload:$selector:$path"
        return AndroidProviderResult.Success(buildJsonObject { put("uploaded", true) })
    }
    override suspend fun cdpWaitFor(selector: String, timeoutMs: Long): AndroidProviderResult {
        systemSideEffects += "browser_wait_for:$selector"
        return AndroidProviderResult.Success(buildJsonObject { put("found", true) })
    }
    override fun targetablePlaybackPlayers(): List<PlaybackPlayerState>? =
        targetablePlayersProvider?.invoke()
    override fun controlTargetablePlayer(playerId: String, action: String): JsonObject? {
        targetedPlaybackActions += playerId to action
        return onTargetableControl?.invoke(playerId, action)
    }
    override fun isMusicActive(): Boolean? = musicActive
    override fun mediaAction(action: String, volumePercent: Int?): JsonObject {
        mediaActions += action
        return onMediaDispatch?.invoke(action, volumePercent)
            ?: buildJsonObject { put("ok", true); put("action", action); put("dispatched", true) }
    }
    override fun volumeAction(action: String, percent: Int?): JsonObject {
        systemSideEffects += "volume:$action:${percent ?: ""}"
        return buildJsonObject { put("ok", true); put("percent", percent ?: 50) }
    }
    override fun openSettings(section: String): ActionOutcome {
        systemSideEffects += "settings:$section"
        return ActionOutcome(true, "ok")
    }
    override suspend fun cdpTabs(): JsonObject? = null
    override suspend fun cdpSelectTab(query: String): ActionOutcome = ActionOutcome(false, "capability_unavailable", "no cdp")
    override suspend fun cdpCloseTab(query: String?): ActionOutcome = ActionOutcome(false, "capability_unavailable", "no cdp")
    override suspend fun cdpNavigate(url: String): ActionOutcome = ActionOutcome(false, "capability_unavailable", "no cdp")
    override fun selectedShellProvider(): String? = shellProvider
    override suspend fun runShell(source: String, timeoutMs: Long, owner: PhoneControlEffectOwner): ShellCommandStatus = shellResult
}

internal class FakePlaybackSink : SpeechPlaybackSink {
    val chunks = mutableListOf<ByteArray>()
    val pauseCalls = mutableListOf<Boolean>()
    var stops = 0
    var playing = false
    override fun playPcm24k(pcm16Le: ByteArray) { chunks += pcm16Le; playing = true }
    override fun pausePlayback(paused: Boolean) { pauseCalls += paused }
    override fun stopImmediate() { stops += 1; playing = false }
    override fun isPlaying(): Boolean = playing
    override fun drain(timeoutMs: Long) { playing = false }
}
