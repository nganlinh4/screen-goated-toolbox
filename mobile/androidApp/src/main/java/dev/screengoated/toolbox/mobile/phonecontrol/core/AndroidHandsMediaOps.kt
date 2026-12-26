package dev.screengoated.toolbox.mobile.phonecontrol.core

import android.content.Context
import android.media.AudioManager
import android.os.SystemClock
import android.view.KeyEvent
import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

internal class AndroidHandsMediaOps(
    private val appContext: Context,
    private val isInputHeld: () -> Boolean,
) {
    fun isMusicActive(): Boolean? =
        appContext.getSystemService(AudioManager::class.java)?.isMusicActive

    fun mediaAction(action: String, volumePercent: Int?, owner: PhoneControlEffectOwner?): JsonObject {
        val audio = appContext.getSystemService(AudioManager::class.java)
            ?: return buildJsonObject { put("ok", false); put("error", "AudioManager unavailable") }
        if (action == "status") {
            return buildJsonObject {
                put("ok", true)
                put("action", "status")
                put("playing", audio.isMusicActive)
            }
        }
        val keyCode = when (action) {
            "play", "resume" -> KeyEvent.KEYCODE_MEDIA_PLAY
            "pause" -> KeyEvent.KEYCODE_MEDIA_PAUSE
            "toggle" -> KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
            "next" -> KeyEvent.KEYCODE_MEDIA_NEXT
            "previous" -> KeyEvent.KEYCODE_MEDIA_PREVIOUS
            "stop" -> KeyEvent.KEYCODE_MEDIA_STOP
            "volume_up" -> return volumeAction("up", null, owner)
            "volume_down" -> return volumeAction("down", null, owner)
            "mute" -> return volumeAction("mute", null, owner)
            "set_volume" -> return volumeAction("set", volumePercent, owner)
            else -> return buildJsonObject { put("ok", false); put("error", "Unsupported playback action: $action") }
        }
        return dispatchWithEffectOwner(
            owner = owner,
            cancelled = { cancelledJson("Cancelled before media key dispatch.") },
            isInputHeld = isInputHeld,
            held = ::inputHeldJson,
        ) {
            val now = SystemClock.uptimeMillis()
            audio.dispatchMediaKeyEvent(KeyEvent(now, now, KeyEvent.ACTION_DOWN, keyCode, 0))
            audio.dispatchMediaKeyEvent(KeyEvent(now, now, KeyEvent.ACTION_UP, keyCode, 0))
            buildJsonObject {
                put("ok", true)
                put("action", action)
                put("dispatched", true)
            }
        }
    }

    fun volumeAction(action: String, percent: Int?, owner: PhoneControlEffectOwner?): JsonObject {
        val audio = appContext.getSystemService(AudioManager::class.java)
            ?: return buildJsonObject { put("ok", false); put("error", "AudioManager unavailable") }
        val maxVol = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
        if (action == "set" && percent == null) {
            return buildJsonObject { put("ok", false); put("error", "volume percent required") }
        }
        if (action != "get") {
            val applied = dispatchWithEffectOwner(
                owner = owner,
                cancelled = { cancelledJson("Cancelled before volume dispatch.") },
                isInputHeld = isInputHeld,
                held = ::inputHeldJson,
            ) {
                when (action) {
                    "up" -> audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_RAISE, 0)
                    "down" -> audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_LOWER, 0)
                    "mute" -> audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_MUTE, 0)
                    "unmute" -> audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_UNMUTE, 0)
                    "set" -> {
                        val pct = checkNotNull(percent).coerceIn(0, 100)
                        audio.setStreamVolume(AudioManager.STREAM_MUSIC, (pct / 100.0 * maxVol).toInt().coerceIn(0, maxVol), 0)
                    }
                    else -> return@dispatchWithEffectOwner buildJsonObject {
                        put("ok", false); put("error", "Unsupported volume action: $action")
                    }
                }
                null
            }
            if (applied != null) return applied
        }
        val current = audio.getStreamVolume(AudioManager.STREAM_MUSIC)
        return buildJsonObject {
            put("ok", true)
            put("volume", current)
            put("max_volume", maxVol)
            put("percent", (current.toDouble() / maxVol.toDouble() * 100.0).toInt())
        }
    }

    private fun cancelledJson(message: String): JsonObject = buildJsonObject {
        put("ok", false)
        put("code", "operation_cancelled")
        put("error", message)
    }
}
