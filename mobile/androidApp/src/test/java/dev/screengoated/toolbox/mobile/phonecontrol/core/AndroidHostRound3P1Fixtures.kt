package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

internal fun noteShown(hands: AndroidHostHands, eyes: AndroidHostEyes) {
    val view = kotlinx.coroutines.runBlocking { eyes.look() }
    val payload = buildJsonObject {
        put("view", controlCoreJson.encodeToJsonElement(CoreView.serializer(), view))
    }.toString().toByteArray(Charsets.UTF_8)
    hands.handleEvent("hands.note_shown", payload)
}

internal fun executeHands(
    hands: AndroidHostHands,
    gen: Long,
    call: String,
    work: JsonObject,
    tool: String = "act",
    changesState: Boolean = false,
    app: String? = null,
): JsonObject = hands.handleCall(
    "hands.execute",
    buildJsonObject {
        put("generation", gen)
        put("call", call)
        put("tool", tool)
        put("changes_state", changesState)
        app?.let { put("app", it) }
        put("work", work)
    },
).jsonObject["answer"]!!.jsonObject

internal fun JsonObject.coreStatus(): String = this["status"]!!.jsonPrimitive.content

internal fun stepsWork(vararg steps: JsonObject) = buildJsonObject {
    put("kind", "steps")
    put("plan", buildJsonObject { put("steps", buildJsonArray { steps.forEach(::add) }) })
}

internal fun planStep(
    action: JsonObject,
    target: JsonObject = JsonObject(emptyMap()),
    optional: Boolean = false,
) = buildJsonObject {
    put("action", action)
    put("target", target)
    put("optional", optional)
}

internal fun clickWork(id: Int, name: String) = stepsWork(
    planStep(
        buildJsonObject { put("kind", "click"); put("button", "left"); put("times", 1) },
        buildJsonObject { put("id", id); put("name", name) },
    ),
)

internal fun typeWork(app: String, text: String, target: JsonObject = JsonObject(emptyMap())) = buildJsonObject {
    put("kind", "steps")
    put("plan", buildJsonObject {
        put("app", app)
        put("steps", buildJsonArray {
            add(planStep(buildJsonObject { put("kind", "type"); put("text", text); put("replace", true) }, target))
        })
    })
}

internal fun sampleObs(
    pkg: String,
    title: String,
    elements: List<AccessibilityElement>,
    gen: Long = 1L,
) = AccessibilityObservation(
    generation = gen,
    observedAtMs = 100L,
    displayRotation = 0,
    densityDpi = 420,
    windows = listOf(
        AccessibilityWindowSnapshot(
            id = 1, displayId = 0, layer = 1, type = "application",
            title = title, packageName = pkg, active = true, focused = true,
            bounds = TargetBounds(0, 0, 1080, 2400),
        ),
    ),
    elements = elements,
    truncated = false,
)

internal fun sampleEl(
    id: Int,
    role: String,
    label: String,
    pkg: String,
    focused: Boolean = false,
    checked: Boolean? = null,
    actions: Set<String> = setOf("click"),
    bounds: TargetBounds = TargetBounds(10, 10, 200, 100),
) = AccessibilityElement(
    id = id, role = role, label = label, value = null, hint = null, stateDescription = null,
    viewId = "$pkg:id/el_$id", packageName = pkg, className = "android.widget.View",
    bounds = bounds, actions = actions, enabled = true, visible = true, focused = focused,
    selected = false, checked = checked, isProtected = false, controllerOwned = false,
    target = PhoneControlTargetIdentity(
        snapshotGeneration = 1L, displayId = 0, windowId = 1L, packageOrSurface = pkg,
        nodeOrDocumentIdentity = "1:$id", bounds = bounds, observationTimestampMs = 100L,
    ),
)

internal class Round3Platform(
    var observation: AccessibilityObservation?,
    private val apps: List<Pair<String, String>> = listOf("Target" to "com.target.app"),
) : HandsPlatform {
    private val delegate = FakeHandsPlatform(observation = observation)
    val launchedApps = mutableListOf<String>()
    val openedUrls = mutableListOf<String>()
    val selectedTabs = mutableListOf<String>()
    val typedCalls = mutableListOf<Triple<String, Boolean, AndroidSurfaceIdentity?>>()
    var onActNode: (suspend (Int, AccessibilityActionVerb) -> ActionOutcome)? = null
    var onTypeText: (suspend (String, Boolean, AndroidSurfaceIdentity?) -> ActionOutcome)? = null
    var onScrollNode: (suspend (Int, Boolean) -> Boolean)? = null

    override fun modelToolsAllowed(): Boolean = true
    override suspend fun observe(): AccessibilityObservation? = observation
    override suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome =
        onActNode?.invoke(targetId, verb) ?: ActionOutcome(true, "ok", verified = true)
    override suspend fun tapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float, y: Float, holdMs: Long?,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome = delegate.tapPoint(lease, x, y, holdMs, owner, expectedVisualRevision)
    override suspend fun swipe(
        lease: AccessibilitySurfaceLease,
        fromX: Float, fromY: Float, toX: Float, toY: Float, durationMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome = delegate.swipe(lease, fromX, fromY, toX, toY, durationMs, owner, expectedVisualRevision)
    override suspend fun scrollNode(targetId: Int, forward: Boolean): Boolean =
        onScrollNode?.invoke(targetId, forward) ?: false
    override suspend fun globalAction(lease: AccessibilitySurfaceLease, action: Int): ActionOutcome =
        delegate.globalAction(lease, action)
    override suspend fun typeText(text: String, replace: Boolean, expectedSurface: AndroidSurfaceIdentity?): ActionOutcome {
        typedCalls += Triple(text, replace, expectedSurface)
        return onTypeText?.invoke(text, replace, expectedSurface) ?: ActionOutcome(true, "ok")
    }
    override suspend fun sendKeys(keys: String, durationMs: Long, expectedSurface: AndroidSurfaceIdentity?): ActionOutcome =
        delegate.sendKeys(keys, durationMs, expectedSurface)
    override fun openUrl(url: String): AndroidProviderResult {
        openedUrls += url
        return AndroidProviderResult.Success(buildJsonObject { put("opened_url", url) })
    }
    override fun launchApp(name: String): AndroidProviderResult {
        launchedApps += name
        return AndroidProviderResult.Success(buildJsonObject { put("package", name) })
    }
    override fun listApps(): List<Pair<String, String>> = apps
    override suspend fun systemQuery(domain: String, query: String): AndroidProviderResult = delegate.systemQuery(domain, query)
    override fun readFileText(path: String, maxChars: Int): AndroidProviderResult = delegate.readFileText(path, maxChars)
    override fun mediaAction(action: String, volumePercent: Int?): JsonObject = delegate.mediaAction(action, volumePercent)
    override fun volumeAction(action: String, percent: Int?): JsonObject = delegate.volumeAction(action, percent)
    override fun openSettings(section: String): ActionOutcome = delegate.openSettings(section)
    override suspend fun cdpTabs(): JsonObject? = null
    override suspend fun cdpSelectTab(query: String): ActionOutcome {
        selectedTabs += query
        return ActionOutcome(true, "ok")
    }
    override suspend fun cdpCloseTab(query: String?): ActionOutcome = delegate.cdpCloseTab(query)
    override suspend fun cdpNavigate(url: String): ActionOutcome = ActionOutcome(false, "capability_unavailable")
    override fun selectedShellProvider(): String? = null
    override suspend fun runShell(
        source: String, timeoutMs: Long,
        owner: PhoneControlEffectOwner,
    ): ShellCommandStatus = delegate.runShell(source, timeoutMs, owner)
}
