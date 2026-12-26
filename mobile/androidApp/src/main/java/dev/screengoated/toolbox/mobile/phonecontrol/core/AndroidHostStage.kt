package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog
import java.io.Closeable
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** Receiver for stage and runtime status updates emitted by the Rust Control core. */
internal interface StageStateSink {
    fun onCaption(input: String?, output: String?)
    fun onResult(summary: String?, payload: JsonObject)
    fun onJobState(label: String?, active: Boolean)
    fun onWatching(watching: Boolean)
    fun onClear(ids: List<String>)
    fun onSessionEvent(event: JsonObject)
    fun onUserNotice(level: String, message: String)
    fun onSwitchesChanged(voiceOn: Boolean, earOn: Boolean) {}
    fun onTaskFinished(goalId: Long?, status: String, summary: String) {}
    fun onSessionEnded(reason: String) {}
}

/**
 * Handles `stage.*` and `runtime.*` host calls/events matching
 * `native/control_core/src/jni_bridge/protocol.rs::ops`.
 *
 * Android renders stage state through the orb overlay caption and service status;
 * freeform desktop annotations are acknowledged honestly as unsupported on mobile.
 */
internal class AndroidHostStage(
    private val sink: StageStateSink,
    private val logSink: (String) -> Unit = { message -> PhoneControlLog.i(TAG, message) },
    private val schedulerFactory: () -> ScheduledExecutorService = {
        Executors.newSingleThreadScheduledExecutor { task ->
            Thread(task, "sgt-stage-hush").apply { isDaemon = true }
        }
    },
) : Closeable {
    private val activeSummary = AtomicReference<String?>(null)
    private val watching = AtomicReference(false)
    private val activeJob = AtomicReference<String?>(null)
    private val hushLock = Any()
    private var hushScheduler: ScheduledExecutorService? = null
    private var pendingHush: ScheduledFuture<*>? = null

    fun handleCall(op: String, request: JsonObject): JsonElement = when (op) {
        "stage.show" -> applyDraw(request)
        "stage.clear_marks", "stage.clear_all" -> {
            val ids = (request["ids"] as? JsonArray)
                .orEmpty()
                .mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
            if (ids.isEmpty() || op == "stage.clear_all") {
                cancelPendingHush()
                activeSummary.set(null)
            }
            sink.onClear(ids)
            buildJsonObject { put("cleared", true) }
        }
        "stage.active_summary" -> buildJsonObject {
            activeSummary.get()?.let { put("summary", it) }
        }
        else -> throw IllegalArgumentException("Unsupported stage op: $op")
    }

    fun handleEvent(op: String, payload: ByteArray) {
        val text = payload.toString(Charsets.UTF_8).trim()
        val obj = if (text.startsWith('{')) {
            runCatching { controlCoreJson.parseToJsonElement(text) as? JsonObject }.getOrNull()
        } else {
            null
        } ?: JsonObject(emptyMap())
        when (op) {
            "stage.show_heard" -> {
                cancelPendingHush()
                val heard = obj.stringField("text").orEmpty()
                sink.onCaption(input = heard, output = null)
            }
            "stage.show_say" -> {
                cancelPendingHush()
                val say = obj.stringField("text").orEmpty()
                if (say.isNotBlank()) activeSummary.set(say)
                sink.onCaption(input = null, output = say)
            }
            "stage.hush_text" -> {
                val afterMs = (obj["after_ms"] as? JsonPrimitive)?.longOrNull?.coerceAtLeast(0L) ?: 0L
                scheduleHush(afterMs)
            }
            "stage.set_result" -> {
                val summary = obj.stringField("text") ?: obj.stringField("summary")
                activeSummary.set(summary)
                sink.onResult(summary, obj)
            }
            "stage.set_job" -> {
                val label = obj.stringField("label")
                val active = !label.isNullOrBlank()
                activeJob.set(if (active) label else null)
                sink.onJobState(label, active)
            }
            "stage.set_watching" -> {
                val isWatching = (obj["watching"] as? JsonPrimitive)?.booleanOrNull ?: false
                watching.set(isWatching)
                sink.onWatching(isWatching)
            }
            "stage.set_switches" -> {
                val voiceOn = (obj["voice_on"] as? JsonPrimitive)?.booleanOrNull ?: true
                val earOn = (obj["ear_on"] as? JsonPrimitive)?.booleanOrNull ?: true
                sink.onSwitchesChanged(voiceOn, earOn)
            }
            "stage.clear_marks" -> {
                val ids = (obj["ids"] as? JsonArray)
                    .orEmpty()
                    .mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
                if (ids.isEmpty()) {
                    cancelPendingHush()
                    activeSummary.set(null)
                }
                sink.onClear(ids)
            }
            "stage.clear_all" -> {
                cancelPendingHush()
                activeSummary.set(null)
                activeJob.set(null)
                watching.set(false)
                sink.onClear(emptyList())
            }
            "runtime.log" -> {
                val line = obj.stringField("line") ?: text
                val formatted = formatAllowlistedCoreLogLine(line)
                if (formatted != null) logSink(formatted)
            }
            "runtime.notify_failure" -> {
                val level = obj.stringField("level") ?: "error"
                val message = obj.stringField("message") ?: text
                if (message.isNotBlank()) sink.onUserNotice(level, message)
            }
            "runtime.task_finished" -> {
                val goalId = obj.strictLongField("goal_id")?.takeIf { it > 0L }
                val status = obj.stringField("status").orEmpty().ifBlank { "unknown" }
                val summary = obj.stringField("summary").orEmpty()
                sink.onTaskFinished(goalId, status, summary)
            }
            "runtime.session_ended" -> {
                cancelPendingHush()
                val reason = obj.stringField("reason") ?: "ended"
                sink.onSessionEvent(obj)
                sink.onSessionEnded(reason)
            }
            "runtime.capture_json",
            "runtime.capture_frame",
            -> Unit
        }
    }

    override fun close() {
        synchronized(hushLock) {
            pendingHush?.cancel(false)
            pendingHush = null
            hushScheduler?.shutdownNow()
            hushScheduler = null
        }
    }

    private fun scheduleHush(afterMs: Long) {
        if (afterMs <= 0L) {
            cancelPendingHush()
            sink.onCaption(input = "", output = "")
            return
        }
        synchronized(hushLock) {
            pendingHush?.cancel(false)
            val executor = hushScheduler ?: schedulerFactory().also { hushScheduler = it }
            lateinit var future: ScheduledFuture<*>
            future = executor.schedule(
                {
                    val isCurrent = synchronized(hushLock) {
                        if (pendingHush === future) {
                            pendingHush = null
                            true
                        } else {
                            false
                        }
                    }
                    if (isCurrent) sink.onCaption(input = "", output = "")
                },
                afterMs,
                TimeUnit.MILLISECONDS,
            )
            pendingHush = future
        }
    }

    private fun cancelPendingHush() {
        synchronized(hushLock) {
            pendingHush?.cancel(false)
            pendingHush = null
        }
    }

    private fun applyDraw(request: JsonObject): JsonElement {
        val summary = request.stringField("caption")
            ?: request.stringField("summary")
            ?: request.stringField("text")
        if (!summary.isNullOrBlank()) {
            cancelPendingHush()
            activeSummary.set(summary)
            sink.onCaption(null, summary)
        }
        return buildJsonObject {
            put("shown", !summary.isNullOrBlank())
            put("overlay_kind", "android_orb_caption")
            put("freeform_annotations_supported", false)
        }
    }

    private fun JsonObject.stringField(name: String): String? =
        (get(name) as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.contentOrNull

    private companion object {
        const val TAG = "SGTControlCore"
    }
}

/**
 * Extracts ONLY allowlisted structural key=value fields from a Rust
 * `control_core` log line. Free text, transcripts, titles, and URLs are dropped.
 */
internal fun formatAllowlistedCoreLogLine(line: String): String? {
    val trimmed = line.trim()
    if (trimmed.isEmpty()) return null
    val kept = mutableListOf<String>()
    for (token in CORE_LOG_TOKEN.findAll(trimmed)) {
        val key = token.groupValues[1]
        val value = token.groupValues[2]
        if (key !in ALLOWED_CORE_LOG_KEYS) continue
        val safe = when {
            key in CORE_LOG_BOOLEAN_KEYS -> value == "true" || value == "false"
            key in CORE_LOG_INT_KEYS -> value.toLongOrNull() != null
            key in CORE_LOG_FLOAT_KEYS -> value.toDoubleOrNull()?.isFinite() == true
            else -> SAFE_CORE_SYMBOL.matches(value)
        }
        if (safe) kept.add("$key=$value")
    }
    return if (kept.isEmpty()) null else "control_core_log ${kept.joinToString(" ")}"
}

private val CORE_LOG_TOKEN = Regex("""(?:^|\s)([A-Za-z][A-Za-z0-9_]*)=([^\s,;\]]+)""")
private val SAFE_CORE_SYMBOL = Regex("""[A-Za-z][A-Za-z0-9_.:$-]{0,63}""")
private val CORE_LOG_BOOLEAN_KEYS = setOf("resuming", "shown")
private val CORE_LOG_INT_KEYS = setOf(
    "turn",
    "elapsed_ms",
    "batch",
    "round",
    "duration_ms",
    "count",
    "acted_ms",
    "total_ms",
    "behind",
    "parts",
    "failures",
)
private val CORE_LOG_FLOAT_KEYS = setOf("conf", "other", "loses")
private val ALLOWED_CORE_LOG_KEYS = setOf(
    "event",
    "status",
    "tool",
    "state",
) + CORE_LOG_BOOLEAN_KEYS + CORE_LOG_INT_KEYS + CORE_LOG_FLOAT_KEYS
