package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog
import kotlinx.serialization.json.JsonElement

/**
 * Single JNI callback router forwarding `callHost` and `emitEvent` calls from
 * `native/control_core/src/jni_bridge.rs` to modular Android host adapters.
 *
 * Guarantees no Kotlin exception escapes back across JNI.
 */
internal class AndroidControlHostDispatcher(
    private val eyes: AndroidHostEyes,
    private val hands: AndroidHostHands,
    private val transport: AndroidHostTransport,
    private val orbAudio: AndroidHostOrbAudio,
    private val stage: AndroidHostStage,
) : ControlCoreHostCallback {

    override fun callHost(op: String, requestJson: ByteArray, binaryArg: ByteArray?): ByteArray =
        try {
            val request = parseRequestObject(requestJson)
            val result: JsonElement = when {
                op.startsWith("eyes.") -> eyes.handleCall(op, request)
                op.startsWith("hands.") -> hands.handleCall(op, request)
                op.startsWith("transport.") -> transport.handleCall(op, request)
                op.startsWith("audio.") -> orbAudio.handleCall(op, request)
                op.startsWith("stage.") -> stage.handleCall(op, request)
                else -> throw IllegalArgumentException("Unknown host op: $op")
            }
            hostOk(result)
        } catch (error: Throwable) {
            PhoneControlLog.w(TAG, "call_host_failed op=$op error=${error.message}")
            hostErr(error.message ?: error.javaClass.simpleName)
        }

    override fun emitEvent(op: String, payload: ByteArray) {
        try {
            when {
                op.startsWith("hands.") -> hands.handleEvent(op, payload)
                op.startsWith("audio.") || op.startsWith("orb.") -> orbAudio.handleEvent(op, payload)
                op.startsWith("stage.") || op.startsWith("runtime.") -> stage.handleEvent(op, payload)
                else -> PhoneControlLog.d(TAG, "unhandled_event op=$op bytes=${payload.size}")
            }
        } catch (error: Throwable) {
            PhoneControlLog.w(TAG, "emit_event_failed op=$op error=${error.message}")
        }
    }

    fun close() {
        runCatching { hands.retire("pressed_stop") }
        runCatching { transport.closeAll() }
        runCatching { orbAudio.close() }
        runCatching { stage.close() }
    }

    private companion object {
        const val TAG = "SGTControlCoreHost"
    }
}
