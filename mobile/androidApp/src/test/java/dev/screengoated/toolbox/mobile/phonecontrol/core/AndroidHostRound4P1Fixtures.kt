package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

internal const val ROUND4_PKG = "com.example.app"

internal fun firstStepCode(ans: JsonObject): String =
    ans["steps"]!!.jsonArray[0].jsonObject["code"]!!.jsonPrimitive.content

internal fun pointTarget(x: Int, y: Int) = buildJsonObject {
    put("point", buildJsonArray { add(x); add(y) })
}

internal fun idTarget(id: Int, name: String) = buildJsonObject {
    put("id", id)
    put("name", name)
}

internal fun dragStep(from: JsonObject, to: JsonObject, optional: Boolean = false) = planStep(
    buildJsonObject { put("kind", "drag"); put("to", to) },
    target = from,
    optional = optional,
)

internal fun replaceWork(app: String?, text: String, target: JsonObject = JsonObject(emptyMap())) = buildJsonObject {
    put("kind", "steps")
    put("plan", buildJsonObject {
        app?.let { put("app", it) }
        put("steps", buildJsonArray {
            add(planStep(buildJsonObject { put("kind", "type"); put("text", text); put("replace", true) }, target))
        })
    })
}

internal fun executeWithRejected(
    hands: AndroidHostHands,
    gen: Long,
    call: String,
    rejected: List<JsonObject>,
    work: JsonObject,
): JsonObject = hands.handleCall(
    "hands.execute",
    buildJsonObject {
        put("generation", gen)
        put("call", call)
        put("tool", "act")
        put("include_view", false)
        put("rejected_targets", buildJsonArray { rejected.forEach(::add) })
        put("work", work)
    },
).jsonObject["answer"]!!.jsonObject

internal fun rejectedEntry(name: String, kind: String, mark: String) = buildJsonObject {
    put("resolved_name", name)
    put("resolved_kind", kind)
    put("owner", ROUND4_PKG)
    put("mark", mark)
}

internal fun editorEl(id: Int, label: String, focused: Boolean, bounds: TargetBounds) = sampleEl(
    id = id, role = "text_field", label = label, pkg = ROUND4_PKG,
    focused = focused, actions = setOf("click", "fill"), bounds = bounds,
)

internal data class TypeWriteRecord(
    val text: String,
    val replace: Boolean,
    val expectedSurface: AndroidSurfaceIdentity?,
    val expectedTarget: PhoneControlTargetIdentity?,
)

internal class Round4Platform(
    var observation: AccessibilityObservation?,
) : HandsPlatform by FakeHandsPlatform(observation = observation) {
    val actNodeCalls = mutableListOf<Pair<Int, AccessibilityActionVerb>>()
    val tapPoints = mutableListOf<Pair<Float, Float>>()
    val swipes = mutableListOf<List<Float>>()
    val typeWrites = mutableListOf<TypeWriteRecord>()
    var onActNode: (suspend (Int, AccessibilityActionVerb) -> ActionOutcome)? = null
    var onTap: (suspend (Float, Float, Long?) -> ActionOutcome)? = null
    var onScrollNode: (suspend (Int, Boolean) -> Boolean)? = null

    override fun listApps(): List<Pair<String, String>> = listOf("Example App" to ROUND4_PKG)
    override suspend fun observe(): AccessibilityObservation? = observation
    override suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome {
        actNodeCalls += targetId to verb
        return onActNode?.invoke(targetId, verb) ?: ActionOutcome(true, "ok", verified = true)
    }
    override suspend fun tapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float, y: Float, holdMs: Long?,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        tapPoints += x to y
        return onTap?.invoke(x, y, expectedVisualRevision) ?: ActionOutcome(true, "ok")
    }
    override suspend fun swipe(
        lease: AccessibilitySurfaceLease,
        fromX: Float, fromY: Float, toX: Float, toY: Float, durationMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        swipes += listOf(fromX, fromY, toX, toY)
        return ActionOutcome(true, "ok")
    }
    override suspend fun scrollNode(targetId: Int, forward: Boolean): Boolean =
        onScrollNode?.invoke(targetId, forward) ?: false
    override suspend fun typeText(text: String, replace: Boolean, expectedSurface: AndroidSurfaceIdentity?): ActionOutcome =
        typeText(text, replace, expectedSurface, expectedTarget = null)
    override suspend fun typeText(
        text: String,
        replace: Boolean,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome {
        typeWrites += TypeWriteRecord(text, replace, expectedSurface, expectedTarget)
        return ActionOutcome(true, "ok")
    }
}
