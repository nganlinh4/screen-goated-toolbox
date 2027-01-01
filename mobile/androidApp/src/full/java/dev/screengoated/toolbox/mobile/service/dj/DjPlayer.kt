package dev.screengoated.toolbox.mobile.service.dj

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import androidx.core.content.ContextCompat

/** Makes the DJ behave like any other music player of the phone. Main thread only. */
internal class DjPlayer(private val context: Context, private val remote: (play: Boolean) -> Unit) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private var playing = false

    /** Another app plays only for a moment, and then it is our turn again. */
    private var comesBack = false

    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build(),
        )
        .setOnAudioFocusChangeListener { change ->
            when (change) {
                AudioManager.AUDIOFOCUS_LOSS -> pause(andComeBack = false)
                AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> pause(andComeBack = true)
                AudioManager.AUDIOFOCUS_GAIN -> if (comesBack) remote(true)
            }
        }
        .build()

    /** The headphones came off, and nobody wants the music on the loudspeaker then. */
    private val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = pause(andComeBack = false)
    }

    fun show(now: DjNow) {
        if (now.playing != playing) {
            playing = now.playing
            if (playing) begin() else end()
        }
        DjPlaybackService.show(context)
    }

    fun close() {
        comesBack = false
        if (playing) end()
        playing = false
        audio.abandonAudioFocusRequest(focus)
        DjPlaybackService.hide()
    }

    private fun begin() {
        comesBack = false
        audio.requestAudioFocus(focus)
        ContextCompat.registerReceiver(
            context,
            unplugged,
            IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    private fun end() {
        context.unregisterReceiver(unplugged)
        if (!comesBack) audio.abandonAudioFocusRequest(focus)
    }

    private fun pause(andComeBack: Boolean) {
        comesBack = andComeBack && playing
        remote(false)
    }
}
