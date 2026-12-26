package dev.screengoated.toolbox.mobile.phonecontrol.core

import androidx.annotation.Keep
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject

/**
 * Host callback invoked from Rust (`native/control_core/src/jni_bridge.rs`).
 *
 * Implementations must catch all throwables and encode failures as JSON
 * (`{"ok": false, "error": "..."}`) so no exception crosses the JNI boundary.
 */
@Keep
internal interface ControlCoreHostCallback {
    fun callHost(op: String, requestJson: ByteArray, binaryArg: ByteArray?): ByteArray
    fun emitEvent(op: String, payload: ByteArray)
}

/**
 * Low-level JNI bindings to `libsgt_control_core.so`.
 *
 * The native library is loaded lazily via [ensureLoaded] rather than in a static
 * initializer so JVM unit tests using [ControlCoreBridge] never fail with
 * [UnsatisfiedLinkError].
 */
@Keep
internal object ControlCoreNative {
    @Volatile
    private var loaded: Boolean = false

    fun ensureLoaded() {
        if (loaded) return
        synchronized(this) {
            if (!loaded) {
                System.loadLibrary("sgt_control_core")
                loaded = true
            }
        }
    }

    external fun nativeProtocolVersion(): Int
    external fun nativeStartSession(configJson: ByteArray, hostCallback: ControlCoreHostCallback): Long
    external fun nativePushMicAudio(handle: Long, pcm16Le: ByteArray)
    external fun nativeSubmitText(handle: Long, textUtf8: ByteArray)
    external fun nativeSubmitGoal(handle: Long, goalId: Long, textUtf8: ByteArray)
    external fun nativeUserTakeover(handle: Long, reasonUtf8: ByteArray)
    external fun nativeSetSwitches(handle: Long, voiceOn: Boolean, earOn: Boolean)
    external fun nativeStopSession(handle: Long)
    external fun nativeIsRunning(handle: Long): Boolean
    external fun nativeVetResolvedTarget(handle: Long, requestJson: ByteArray): ByteArray
    external fun nativeCheckBatchPass(handle: Long, requestJson: ByteArray): ByteArray
    external fun nativeOnStreamChunk(reqId: Long, deltaUtf8: ByteArray)
}

/** Mockable Kotlin surface wrapping [ControlCoreNative]. */
internal interface ControlCoreBridge {
    fun protocolVersion(): Int
    fun startSession(config: ControlCoreSessionConfig, hostCallback: ControlCoreHostCallback): Long
    fun pushMicAudio(handle: Long, pcm16Le: ByteArray)
    fun submitText(handle: Long, text: String)
    fun submitGoal(handle: Long, goalId: Long, text: String) {
        submitText(handle, text)
    }
    fun userTakeover(handle: Long, reason: String)
    fun setSwitches(handle: Long, voiceOn: Boolean, earOn: Boolean)
    fun stopSession(handle: Long)
    fun isRunning(handle: Long): Boolean
    fun vetResolvedTarget(handle: Long, requestJson: ByteArray): ByteArray
    fun checkBatchPass(handle: Long, requestJson: ByteArray): ByteArray =
        """{"ok":false,"code":"unavailable","error":"batch pass check unavailable"}"""
            .toByteArray(Charsets.UTF_8)
}

/** Production [ControlCoreBridge] delegating to `libsgt_control_core.so`. */
internal class JniControlCoreBridge(
    private val json: Json = controlCoreJson,
) : ControlCoreBridge {
    override fun protocolVersion(): Int {
        ControlCoreNative.ensureLoaded()
        return ControlCoreNative.nativeProtocolVersion()
    }

    override fun startSession(
        config: ControlCoreSessionConfig,
        hostCallback: ControlCoreHostCallback,
    ): Long {
        ControlCoreNative.ensureLoaded()
        val encoded = json.encodeToString(ControlCoreSessionConfig.serializer(), config)
            .toByteArray(Charsets.UTF_8)
        return ControlCoreNative.nativeStartSession(encoded, hostCallback)
    }

    override fun pushMicAudio(handle: Long, pcm16Le: ByteArray) {
        if (handle == 0L || pcm16Le.isEmpty()) return
        ControlCoreNative.ensureLoaded()
        ControlCoreNative.nativePushMicAudio(handle, pcm16Le)
    }

    override fun submitText(handle: Long, text: String) {
        if (handle == 0L) return
        ControlCoreNative.ensureLoaded()
        ControlCoreNative.nativeSubmitText(handle, text.toByteArray(Charsets.UTF_8))
    }

    override fun submitGoal(handle: Long, goalId: Long, text: String) {
        if (handle == 0L) return
        ControlCoreNative.ensureLoaded()
        ControlCoreNative.nativeSubmitGoal(handle, goalId, text.toByteArray(Charsets.UTF_8))
    }

    override fun userTakeover(handle: Long, reason: String) {
        if (handle == 0L) return
        ControlCoreNative.ensureLoaded()
        ControlCoreNative.nativeUserTakeover(handle, reason.toByteArray(Charsets.UTF_8))
    }

    override fun setSwitches(handle: Long, voiceOn: Boolean, earOn: Boolean) {
        if (handle == 0L) return
        ControlCoreNative.ensureLoaded()
        ControlCoreNative.nativeSetSwitches(handle, voiceOn, earOn)
    }

    override fun stopSession(handle: Long) {
        if (handle == 0L) return
        ControlCoreNative.ensureLoaded()
        ControlCoreNative.nativeStopSession(handle)
    }

    override fun isRunning(handle: Long): Boolean {
        if (handle == 0L) return false
        ControlCoreNative.ensureLoaded()
        return ControlCoreNative.nativeIsRunning(handle)
    }

    override fun vetResolvedTarget(handle: Long, requestJson: ByteArray): ByteArray {
        if (handle == 0L) {
            return """{"ok":false,"code":"session_missing","error":"session not running"}"""
                .toByteArray(Charsets.UTF_8)
        }
        ControlCoreNative.ensureLoaded()
        return ControlCoreNative.nativeVetResolvedTarget(handle, requestJson)
    }

    override fun checkBatchPass(handle: Long, requestJson: ByteArray): ByteArray {
        if (handle == 0L) {
            return """{"ok":false,"code":"session_missing","error":"session not running"}"""
                .toByteArray(Charsets.UTF_8)
        }
        ControlCoreNative.ensureLoaded()
        return ControlCoreNative.nativeCheckBatchPass(handle, requestJson)
    }
}

internal fun parseRequestObject(requestJson: ByteArray): JsonObject {
    if (requestJson.isEmpty()) return JsonObject(emptyMap())
    val text = requestJson.toString(Charsets.UTF_8).trim()
    if (text.isEmpty()) return JsonObject(emptyMap())
    return controlCoreJson.parseToJsonElement(text) as? JsonObject
        ?: throw IllegalArgumentException("Host request payload must be a JSON object")
}

internal fun encodePcm16Le(samples: ShortArray): ByteArray {
    val bytes = ByteArray(samples.size * 2)
    for (i in samples.indices) {
        val sample = samples[i].toInt()
        bytes[i * 2] = (sample and 0xFF).toByte()
        bytes[i * 2 + 1] = ((sample ushr 8) and 0xFF).toByte()
    }
    return bytes
}
