package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.runtime.PhoneControlPlaybackQueue
import dev.screengoated.toolbox.mobile.service.tts.AudioTrackPlayer
import dev.screengoated.toolbox.mobile.shared.live.GenerationPlaybackGate
import java.util.Base64
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.put

/** Sink notified by [AndroidHostOrbAudio] for orb UI and user guidance updates. */
internal interface OrbAudioUiSink {
    fun onOrbState(state: String, caption: String?, iconOverride: String?)
    fun onSoundLevel(level: Float)
    fun onRestoreHome()
    fun onSetupNotice(message: String)
}

/** Platform audio output abstraction so JVM tests can exercise playback routing without AudioTrack. */
internal interface SpeechPlaybackSink {
    fun playPcm24k(pcm16Le: ByteArray)
    fun pausePlayback(paused: Boolean) {}
    fun stopImmediate()
    fun isPlaying(): Boolean
    fun drain(timeoutMs: Long)
    fun release() {}
}

/** Default [SpeechPlaybackSink] backed by Android's [AudioTrackPlayer] and [PhoneControlPlaybackQueue]. */
internal class AndroidSpeechPlaybackSink(
    private val audioPlayer: AudioTrackPlayer,
    queueCapacity: Int = DEFAULT_PLAYBACK_CAPACITY,
) : SpeechPlaybackSink {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val gate = GenerationPlaybackGate()
    private val queue = PhoneControlPlaybackQueue(queueCapacity)
    private val speaking = AtomicBoolean(false)
    private val isPaused = AtomicBoolean(false)
    private val pauseLock = ReentrantLock()
    private val pauseCondition = pauseLock.newCondition()
    private val consumerJob: Job = scope.launch {
        queue.consume { chunk ->
            awaitUnpaused()
            gate.playIfCurrent(chunk) { bytes ->
                speaking.set(true)
                try {
                    audioPlayer.playNativePcm24k(bytes, DEFAULT_OUTPUT_VOLUME_PERCENT)
                } finally {
                    val pending = audioPlayer.debugSnapshot().pendingFrames
                    if (!isPaused.get() && queue.isDrained(pending)) {
                        speaking.set(false)
                    }
                }
            }
        }
    }

    private fun awaitUnpaused() {
        pauseLock.withLock {
            while (isPaused.get() && !Thread.currentThread().isInterrupted) {
                pauseCondition.await()
            }
        }
    }

    override fun playPcm24k(pcm16Le: ByteArray) {
        if (pcm16Le.isEmpty()) return
        speaking.set(true)
        queue.offer(gate.tag(pcm16Le))
    }

    override fun pausePlayback(paused: Boolean) {
        pauseLock.withLock {
            if (isPaused.getAndSet(paused) == paused) return
            if (paused) {
                audioPlayer.pausePlayback()
            } else {
                audioPlayer.resumePlayback()
                pauseCondition.signalAll()
            }
        }
    }

    override fun stopImmediate() {
        pauseLock.withLock {
            isPaused.set(false)
            pauseCondition.signalAll()
        }
        gate.interrupt {
            audioPlayer.stopImmediate()
        }
        queue.discard()
        speaking.set(false)
    }

    override fun isPlaying(): Boolean {
        if (isPaused.get()) return false
        val snapshot = audioPlayer.debugSnapshot()
        val active = snapshot.active || snapshot.pendingFrames > 0L || speaking.get()
        if (!snapshot.active && snapshot.pendingFrames == 0L && queue.isDrained(0L)) {
            speaking.set(false)
            return false
        }
        return active
    }

    override fun drain(timeoutMs: Long) {
        audioPlayer.drain(timeoutMs)
        speaking.set(false)
    }

    override fun release() {
        stopImmediate()
        queue.close()
        consumerJob.cancel()
        scope.cancel()
    }

    private companion object {
        const val DEFAULT_PLAYBACK_CAPACITY = 192
        const val DEFAULT_OUTPUT_VOLUME_PERCENT = 100
    }
}

/**
 * Handles `audio.*` and `orb.*` host calls/events from the Rust Control core.
 */
internal class AndroidHostOrbAudio(
    private val playback: SpeechPlaybackSink,
    private val uiSink: OrbAudioUiSink,
    private val setupNoticeProvider: () -> String? = { null },
    private val loudnessProvider: () -> Double? = { null },
) {
    private val currentOrbState = AtomicReference("idle")
    private val currentCaption = AtomicReference<String?>(null)
    private val currentIcon = AtomicReference<String?>(null)
    private val currentSoundLevel = AtomicReference(0f)

    fun handleCall(op: String, request: JsonObject): JsonElement = when (op) {
        "audio.is_speaking" -> {
            val speaking = playback.isPlaying()
            val loudness = loudnessProvider()
            buildJsonObject {
                put("speaking", speaking)
                if (loudness != null && loudness.isFinite()) {
                    put("loudness", loudness)
                }
            }
        }
        "audio.setup_notice" -> {
            val notice = setupNoticeProvider()?.takeIf(String::isNotBlank)
                ?: request.stringField("message")?.takeIf(String::isNotBlank)
            if (notice != null && request.stringField("message") != null) {
                uiSink.onSetupNotice(notice)
            }
            buildJsonObject {
                if (notice != null) put("notice", notice)
            }
        }
        else -> throw IllegalArgumentException("Unsupported audio/orb op: $op")
    }

    fun handleEvent(op: String, payload: ByteArray) {
        when (op) {
            "audio.speak_pcm" -> handleSpeakPcm(payload)
            "audio.finish_speech" -> playback.drain(DRAIN_TIMEOUT_MS)
            "audio.pause_speech" -> {
                val obj = decodeJsonObject(payload)
                val paused = (obj["paused"] as? JsonPrimitive)?.contentOrNull?.toBooleanStrictOrNull() ?: true
                playback.pausePlayback(paused)
            }
            "audio.hush_speech" -> playback.stopImmediate()
            "orb.set_state" -> {
                val obj = decodeJsonObject(payload)
                val state = obj.stringField("state") ?: "idle"
                val caption = obj.stringField("caption")
                val icon = obj.stringField("icon")
                currentOrbState.set(state)
                currentCaption.set(caption)
                currentIcon.set(icon)
                uiSink.onOrbState(state, caption, icon)
            }
            "orb.set_sound_level" -> {
                val obj = decodeJsonObject(payload)
                val level = (obj.doubleField("level") ?: 0.0).toFloat().coerceIn(0f, 1f)
                currentSoundLevel.set(level)
                uiSink.onSoundLevel(level)
            }
            "orb.restore_home" -> {
                currentOrbState.set("idle")
                currentCaption.set(null)
                currentIcon.set(null)
                currentSoundLevel.set(0f)
                uiSink.onRestoreHome()
            }
        }
    }

    fun close() {
        playback.release()
    }

    private fun handleSpeakPcm(payload: ByteArray) {
        if (payload.isEmpty()) return
        // Accept raw PCM16 LE bytes directly or JSON envelope with base64 pcm16_b64.
        if (payload.first() == '{'.code.toByte()) {
            val obj = runCatching { decodeJsonObject(payload) }.getOrNull()
            val encoded = obj?.stringField("pcm16_b64") ?: obj?.stringField("pcm_b64")
            if (encoded != null) {
                val decoded = runCatching { Base64.getDecoder().decode(encoded) }.getOrNull()
                if (decoded != null && decoded.isNotEmpty()) {
                    playback.playPcm24k(decoded)
                }
                return
            }
        }
        playback.playPcm24k(payload)
    }

    private fun decodeJsonObject(payload: ByteArray): JsonObject {
        if (payload.isEmpty()) return JsonObject(emptyMap())
        val text = payload.toString(Charsets.UTF_8).trim()
        if (text.isEmpty()) return JsonObject(emptyMap())
        return controlCoreJson.parseToJsonElement(text) as? JsonObject ?: JsonObject(emptyMap())
    }

    private fun JsonObject.stringField(name: String): String? =
        (get(name) as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.contentOrNull

    private fun JsonObject.doubleField(name: String): Double? =
        (get(name) as? JsonPrimitive)?.doubleOrNull

    private companion object {
        const val DRAIN_TIMEOUT_MS = 2_000L
    }
}
