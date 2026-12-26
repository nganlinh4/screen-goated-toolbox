package dev.screengoated.toolbox.mobile.phonecontrol

import android.content.Context
import android.os.Process
import android.os.SystemClock
import android.util.Log
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/** Diagnostics are evidence only and can never alter Phone Control state. */
internal object PhoneControlLog {
    @Volatile
    private var diagnosticDirectory: File? = null

    @Volatile
    private var diagnosticSessionId: String = "uninitialized"

    @Volatile
    private var diagnosticProcessRole = PhoneControlDiagnosticProcessRole.PRIMARY

    private val sequence = AtomicLong()
    private val writer = ThreadPoolExecutor(
        1,
        1,
        0L,
        TimeUnit.MILLISECONDS,
        LinkedBlockingQueue(MAX_PENDING_RECORDS),
        { task ->
            Thread(task, "phone-control-diagnostics").apply {
                isDaemon = true
                priority = Thread.MIN_PRIORITY
            }
        },
        ThreadPoolExecutor.DiscardOldestPolicy(),
    )

    fun initialize(
        context: Context,
        processRole: PhoneControlDiagnosticProcessRole =
            PhoneControlDiagnosticProcessRole.PRIMARY,
    ) {
        if (diagnosticDirectory != null) return
        synchronized(this) {
            if (diagnosticDirectory == null) {
                val directory = (
                    context.getExternalFilesDir(DIRECTORY_NAME)
                        ?: File(context.filesDir, DIRECTORY_NAME)
                    ).also { directory -> runCatching { directory.mkdirs() } }
                diagnosticProcessRole = processRole
                diagnosticSessionId =
                    "${processRole.wireName}-${Process.myPid()}-${SystemClock.elapsedRealtime()}"
                sequence.set(0)
                diagnosticDirectory = directory
            }
        }
        record("I", INTERNAL_TAG, "diagnostics_initialized")
    }

    fun d(tag: String, message: String): Int = write("D", tag, message)

    fun i(tag: String, message: String): Int = write("I", tag, message)

    fun w(tag: String, message: String): Int = write("W", tag, message)

    fun e(tag: String, message: String): Int = write("E", tag, message)

    fun e(tag: String, message: String, error: Throwable?): Int = write(
        level = "E",
        tag = tag,
        message = message,
        throwableType = error?.javaClass?.name,
        error = error,
    )

    private fun write(
        level: String,
        tag: String,
        message: String,
        throwableType: String? = null,
        error: Throwable? = null,
    ): Int {
        record(level, tag, message, throwableType)
        val safeTag = normalizeDiagnosticField(tag, MAX_TAG_CHARS)
        val safeSummary = consoleSummary(message, error)
        return runCatching {
            when (level) {
                "D" -> Log.d(safeTag, safeSummary)
                "I" -> Log.i(safeTag, safeSummary)
                "W" -> Log.w(safeTag, safeSummary)
                else -> Log.e(safeTag, safeSummary)
            }
        }.getOrDefault(0)
    }

    private fun record(
        level: String,
        tag: String,
        message: String,
        throwableType: String? = null,
    ) {
        val directory = diagnosticDirectory ?: return
        val timestamp = System.currentTimeMillis()
        val elapsed = SystemClock.elapsedRealtime()
        val sourceThread = Thread.currentThread().name.take(MAX_THREAD_CHARS)
        val safeTag = normalizeDiagnosticField(tag, MAX_TAG_CHARS)
        val parsed = parseDiagnosticEvent(
            normalizeDiagnosticField(message, MAX_MESSAGE_CHARS),
        )
        val safeThrowableType = throwableType?.let {
            normalizeDiagnosticField(it, MAX_THROWABLE_CHARS)
        }
        val recordSequence = sequence.incrementAndGet()
        runCatching {
            writer.execute {
                runCatching {
                    val record = JSONObject()
                        .put("schema_version", RECORD_SCHEMA_VERSION)
                        .put("process_role", diagnosticProcessRole.wireName)
                        .put("session_id", diagnosticSessionId)
                        .put("sequence", recordSequence)
                        .put("timestamp_ms", timestamp)
                        .put("elapsed_ms", elapsed)
                        .put("pid", Process.myPid())
                        .put("thread", sourceThread)
                        .put("level", level)
                        .put("tag", safeTag)
                        .put("event", parsed.name)
                        .put("fields", JSONObject(parsed.fields))
                    if (safeThrowableType != null) {
                        record.put("throwable_type", safeThrowableType)
                    }
                    appendRecord(directory, record.toString())
                }
            }
        }
    }

    private fun appendRecord(directory: File, json: String) {
        if (!directory.exists() && !directory.mkdirs()) return
        val current = File(directory, diagnosticProcessRole.currentFileName)
        if (current.length() >= MAX_FILE_BYTES) {
            val previous = File(directory, diagnosticProcessRole.previousFileName)
            previous.delete()
            if (!current.renameTo(previous)) current.delete()
        }
        FileOutputStream(current, true).bufferedWriter(Charsets.UTF_8).use { output ->
            output.append(json)
            output.newLine()
        }
    }

    internal fun normalizeDiagnosticField(value: String, maxChars: Int): String = value
        .asSequence()
        .map { character -> if (character.isISOControl()) ' ' else character }
        .joinToString(separator = "")
        .replace(WHITESPACE_RUN, " ")
        .trim()
        .take(maxChars)

    internal fun parseDiagnosticEvent(message: String): ParsedDiagnosticEvent {
        val tokens = message.split(' ').filter(String::isNotBlank)
        val event = tokens.firstOrNull()
            ?.takeIf { token -> EVENT_NAME.matches(token) && token in PhoneControlLogFields.EVENT_NAMES }
            ?: FALLBACK_EVENT
        if (event == FALLBACK_EVENT) {
            return ParsedDiagnosticEvent(event, emptyMap())
        }
        val fields = linkedMapOf<String, Any>()
        tokens.drop(1).forEach { token ->
            val match = FIELD_TOKEN.matchEntire(token) ?: return@forEach
            val key = match.groupValues[1]
            val rawValue = match.groupValues[2]
            parseDiagnosticField(key, rawValue)?.let { value -> fields[key] = value }
        }
        return ParsedDiagnosticEvent(event, fields)
    }

    private fun parseDiagnosticField(key: String, rawValue: String): Any? = when {
        key in PhoneControlLogFields.BOOLEAN_FIELD_NAMES && rawValue == "true" -> true
        key in PhoneControlLogFields.BOOLEAN_FIELD_NAMES && rawValue == "false" -> false
        key in PhoneControlLogFields.INTEGER_FIELD_NAMES -> rawValue.toLongOrNull()
        key in PhoneControlLogFields.FLOAT_FIELD_NAMES ->
            rawValue.toDoubleOrNull()?.takeIf { it.isFinite() }
        key in PhoneControlLogFields.SYMBOL_FIELD_NAMES && SAFE_SYMBOL_VALUE.matches(rawValue) ->
            rawValue.take(MAX_FIELD_VALUE_CHARS)
        else -> null
    }

    internal fun consoleSummary(message: String, error: Throwable?): String {
        val parsed = parseDiagnosticEvent(
            normalizeDiagnosticField(message, MAX_MESSAGE_CHARS),
        )
        return buildString {
            append(parsed.name)
            parsed.fields.forEach { (key, value) ->
                append(' ').append(key).append('=').append(value)
            }
            error?.let { throwable ->
                append(" throwable_type=").append(throwable.javaClass.name)
                throwable.stackTrace.take(MAX_CONSOLE_STACK_FRAMES)
                    .forEachIndexed { index, frame ->
                        append(" frame_").append(index + 1).append('=')
                        append(
                            normalizeDiagnosticField(
                                "${frame.className}.${frame.methodName}:${frame.lineNumber}",
                                MAX_STACK_FRAME_CHARS,
                            ).replace(UNSAFE_STACK_TOKEN, "_"),
                        )
                    }
            }
        }
    }

    internal data class ParsedDiagnosticEvent(
        val name: String,
        val fields: Map<String, Any>,
    )

    private const val INTERNAL_TAG = "SGTPhoneControlDiagnostics"
    private const val DIRECTORY_NAME = "phone-control-diagnostics"
    internal const val RECORD_SCHEMA_VERSION = 3
    private const val MAX_PENDING_RECORDS = 512
    private const val MAX_FILE_BYTES = 1_048_576L
    private const val MAX_TAG_CHARS = 96
    private const val MAX_MESSAGE_CHARS = 1_024
    private const val MAX_THROWABLE_CHARS = 192
    private const val MAX_THREAD_CHARS = 96
    private const val MAX_FIELD_VALUE_CHARS = 256
    private const val MAX_CONSOLE_STACK_FRAMES = 6
    private const val MAX_STACK_FRAME_CHARS = 192
    private const val FALLBACK_EVENT = "diagnostic_event"
    private val EVENT_NAME = Regex("[A-Za-z][A-Za-z0-9_.-]*")
    private val FIELD_TOKEN = Regex("([A-Za-z][A-Za-z0-9_.-]*)=(\\S+)")
    private val SAFE_SYMBOL_VALUE = Regex("[A-Za-z][A-Za-z0-9_.:$-]*")
    private val UNSAFE_STACK_TOKEN = Regex("[^A-Za-z0-9_.:$-]")
    private val WHITESPACE_RUN = Regex(" +")
}

internal enum class PhoneControlDiagnosticProcessRole(
    val wireName: String,
    private val journalSuffix: String?,
) {
    PRIMARY("primary", null),
    AUTHORITY_BRIDGE("authority_bridge", "authority-bridge"),
    ;

    val currentFileName: String
        get() = journalSuffix?.let { "events.$it.jsonl" } ?: "events.jsonl"

    val previousFileName: String
        get() = journalSuffix?.let { "events.$it.previous.jsonl" }
            ?: "events.previous.jsonl"
}
