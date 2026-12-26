package dev.screengoated.toolbox.mobile.phonecontrol.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

internal const val CORE_STOPPED_NEXT: String =
    "Do not continue on your own. Follow what the user says next. If they only added something, finish the rest too."

/** Treats `null`, [JsonNull], and non-[JsonObject] elements uniformly as absent. */
internal fun JsonElement?.jsonObjectOrNull(): JsonObject? =
    this as? JsonObject

/** Treats `null`, [JsonNull], and non-[JsonArray] elements uniformly as absent. */
internal fun JsonElement?.jsonArrayOrNull(): JsonArray? =
    this as? JsonArray

/** Returns null when the element is missing or [JsonNull]. */
internal fun JsonElement?.nonNullOrNull(): JsonElement? =
    if (this == null || this is JsonNull) null else this

internal fun JsonObject.stringField(name: String): String? =
    (get(name) as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.contentOrNull

internal fun JsonObject.intField(name: String): Int? =
    (get(name) as? JsonPrimitive)?.intOrNull

internal fun JsonObject.longField(name: String): Long? =
    (get(name) as? JsonPrimitive)?.longOrNull

internal fun JsonObject.doubleField(name: String): Double? =
    (get(name) as? JsonPrimitive)?.doubleOrNull

internal fun JsonObject.booleanField(name: String): Boolean? =
    (get(name) as? JsonPrimitive)?.booleanOrNull

internal fun JsonObject.strictIntField(name: String): Int? {
    val prim = get(name) as? JsonPrimitive ?: return null
    if (prim.isString) return null
    val raw = prim.contentOrNull ?: return null
    return raw.toIntOrNull()
}

internal fun JsonObject.strictLongField(name: String): Long? {
    val prim = get(name) as? JsonPrimitive ?: return null
    if (prim.isString) return null
    val raw = prim.contentOrNull ?: return null
    return raw.toLongOrNull()
}

internal fun JsonObject.strictBooleanField(name: String): Boolean? {
    val prim = get(name) as? JsonPrimitive ?: return null
    if (prim.isString) return null
    return when (prim.contentOrNull) {
        "true" -> true
        "false" -> false
        else -> null
    }
}

/**
 * Mirrors `native/control_core/src/types/work.rs::Stopped::reason`.
 */
internal fun coreStoppedReason(reason: String?): String = when (reason?.trim()?.lowercase()) {
    "escape_pressed" -> "the user pressed Escape to stop you"
    "mouse_moved" -> "the user took the mouse"
    "pressed_stop" -> "the user pressed stop"
    "user_spoke" -> "the user started speaking"
    "withdrawn", null, "" -> "the request was withdrawn"
    else -> reason.trim()
}

/**
 * Formats a tool answer JSON matching `native/control_core/src/hands_shared/mod.rs::answer`
 * verbatim: `finished_steps`, `of`, optional `notes`, and `status` in
 * `done` | `problem` | `stopped` (with `problem` or `because` + `next`).
 */
internal fun coreAnswer(
    finishedSteps: Int,
    of: Int,
    notes: List<String> = emptyList(),
    problem: String? = null,
    stoppedBecause: String? = null,
    extras: JsonObjectBuilder.() -> Unit = {},
): JsonObject = buildJsonObject {
    put("finished_steps", finishedSteps.coerceAtLeast(0))
    put("of", of.coerceAtLeast(0))
    val cleanNotes = notes.filter(String::isNotBlank)
    if (cleanNotes.isNotEmpty()) {
        put("notes", buildJsonArray { cleanNotes.forEach { add(JsonPrimitive(it)) } })
    }
    when {
        stoppedBecause != null -> {
            put("status", "stopped")
            put("because", coreStoppedReason(stoppedBecause))
            put("next", CORE_STOPPED_NEXT)
        }
        problem != null -> {
            put("status", "problem")
            put("problem", problem)
        }
        else -> put("status", "done")
    }
    extras()
}

internal fun JsonObject.isCoreDone(): Boolean = stringField("status") == "done"
