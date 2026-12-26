package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

internal const val ROUND5_APP_PKG = ROUND4_PKG
internal const val ROUND5_OTHER_PKG = "com.other.app"

internal fun pressWork(app: String?, keys: String) = buildJsonObject {
    put("kind", "steps")
    put("plan", buildJsonObject {
        app?.let { put("app", it) }
        put("steps", buildJsonArray {
            add(planStep(buildJsonObject { put("kind", "press"); put("keys", keys) }))
        })
    })
}

internal fun surfaceObs(
    pkg: String,
    windowId: Int,
    title: String,
    elements: List<AccessibilityElement>,
    gen: Long,
) = AccessibilityObservation(
    generation = gen,
    observedAtMs = 100L + gen,
    displayRotation = 0,
    densityDpi = 420,
    windows = listOf(
        AccessibilityWindowSnapshot(
            id = windowId, displayId = 0, layer = 1, type = "application",
            title = title, packageName = pkg, active = true, focused = true,
            bounds = TargetBounds(0, 0, 1080, 2400),
        ),
    ),
    elements = elements,
    truncated = false,
)

internal fun otherSurfaceEditor(
    id: Int,
    pkg: String,
    windowId: Long,
    label: String,
    bounds: TargetBounds,
) = AccessibilityElement(
    id = id, role = "text_field", label = label, value = "existing", hint = null, stateDescription = null,
    viewId = "$pkg:id/el_$id", packageName = pkg, className = "android.widget.EditText",
    bounds = bounds, actions = setOf("click", "fill"), enabled = true, visible = true,
    focused = true, selected = false, checked = null, isProtected = false, controllerOwned = false,
    target = PhoneControlTargetIdentity(
        snapshotGeneration = 2L, displayId = 0, windowId = windowId, packageOrSurface = pkg,
        nodeOrDocumentIdentity = "$windowId:$id", bounds = bounds, observationTimestampMs = 102L,
    ),
)

internal class Round5Platform(
    var observation: AccessibilityObservation?,
) : HandsPlatform by FakeHandsPlatform(observation = observation) {
    val typeWrites = mutableListOf<TypeWriteRecord>()
    val typeWriteCount = AtomicInteger(0)
    val keySendCount = AtomicInteger(0)
    val tapCount = AtomicInteger(0)
    var onObserve: (suspend () -> AccessibilityObservation?)? = null
    var onTap: (suspend () -> ActionOutcome)? = null
    var onActNode: (suspend (Int, AccessibilityActionVerb) -> ActionOutcome)? = null

    override fun listApps(): List<Pair<String, String>> = listOf(
        "Example App" to ROUND5_APP_PKG,
        "Other App" to ROUND5_OTHER_PKG,
    )

    override suspend fun observe(): AccessibilityObservation? =
        onObserve?.invoke() ?: observation

    override suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome =
        onActNode?.invoke(targetId, verb) ?: ActionOutcome(true, "ok", verified = true)

    override suspend fun tapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float,
        y: Float,
        holdMs: Long?,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        tapCount.incrementAndGet()
        return onTap?.invoke() ?: ActionOutcome(true, "ok")
    }

    override suspend fun typeText(
        text: String,
        replace: Boolean,
        expectedSurface: AndroidSurfaceIdentity?,
    ): ActionOutcome = typeText(text, replace, expectedSurface, expectedTarget = null)

    override suspend fun typeText(
        text: String,
        replace: Boolean,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome {
        typeWriteCount.incrementAndGet()
        synchronized(typeWrites) {
            typeWrites += TypeWriteRecord(text, replace, expectedSurface, expectedTarget)
        }
        return ActionOutcome(true, "ok")
    }

    override suspend fun sendKeys(
        keys: String,
        durationMs: Long,
        expectedSurface: AndroidSurfaceIdentity?,
    ): ActionOutcome = sendKeys(keys, durationMs, expectedSurface, expectedTarget = null)

    override suspend fun sendKeys(
        keys: String,
        durationMs: Long,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome {
        keySendCount.incrementAndGet()
        return ActionOutcome(true, "ok")
    }
}
