package dev.screengoated.toolbox.mobile.service.dj

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.IBinder
import dev.screengoated.toolbox.mobile.R
import dev.screengoated.toolbox.mobile.service.ForegroundNotificationIds
import dev.screengoated.toolbox.mobile.service.tryStartForegroundService
import dev.screengoated.toolbox.mobile.ui.i18n.uiLocalized

/** Keeps the music alive behind other apps, with its buttons in the notification and on the lock screen. */
class DjPlaybackService : Service() {
    private lateinit var mediaSession: MediaSession

    override fun onCreate() {
        super.onCreate()
        running = this
        createChannel()
        mediaSession = MediaSession(this, "dj-playback").apply {
            setCallback(
                object : MediaSession.Callback() {
                    override fun onPlay() = Unit.also { DjSession.current?.remote(true) }
                    override fun onPause() = Unit.also { DjSession.current?.remote(false) }
                    override fun onStop() = stop()
                },
            )
            setSessionActivity(openPage())
            isActive = true
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Android wants the notification after every start, even when the DJ is closed already.
        publish()
        when (intent?.action) {
            ACTION_PLAY -> DjSession.current?.remote(true)
            ACTION_PAUSE -> DjSession.current?.remote(false)
            ACTION_STOP -> stop()
        }
        if (DjSession.current == null) finish()
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        running = null
        mediaSession.release()
        super.onDestroy()
    }

    private fun stop() {
        DjSession.current?.order("close_window")
        finish()
    }

    private fun finish() {
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private fun publish() {
        val now = DjSession.current?.now ?: DjNow()
        val words = uiLocalized()
        val title = now.names.ifBlank { words.getString(R.string.dj_notification_title) }
        mediaSession.setPlaybackState(
            PlaybackState.Builder()
                .setActions(
                    PlaybackState.ACTION_STOP or PlaybackState.ACTION_PLAY_PAUSE or
                        if (now.playing) PlaybackState.ACTION_PAUSE else PlaybackState.ACTION_PLAY,
                )
                .setState(
                    if (now.playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED,
                    PlaybackState.PLAYBACK_POSITION_UNKNOWN,
                    1f,
                )
                .build(),
        )
        mediaSession.setMetadata(
            MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, words.getString(R.string.dj_notification_title))
                .build(),
        )
        val toggle = if (now.playing) {
            button(R.drawable.ms_pause, words.getString(R.string.notification_action_pause), ACTION_PAUSE)
        } else {
            button(R.drawable.ms_play_arrow, words.getString(R.string.notification_action_play), ACTION_PLAY)
        }
        val notification = Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setContentTitle(title)
            .setContentText(words.getString(R.string.dj_notification_text))
            .setContentIntent(openPage())
            .setOngoing(now.playing)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(toggle)
            .addAction(button(R.drawable.ms_stop, words.getString(R.string.notification_action_stop), ACTION_STOP))
            .setStyle(
                Notification.MediaStyle()
                    .setMediaSession(mediaSession.sessionToken)
                    .setShowActionsInCompactView(0, 1),
            )
            .build()
        startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
    }

    private fun button(icon: Int, title: CharSequence, action: String): Notification.Action =
        Notification.Action.Builder(
            Icon.createWithResource(this, icon),
            title,
            PendingIntent.getService(this, 0, Intent(this, javaClass).setAction(action), PendingIntent.FLAG_IMMUTABLE),
        ).build()

    private fun openPage(): PendingIntent =
        PendingIntent.getActivity(this, 0, DjActivity.intent(this), PendingIntent.FLAG_IMMUTABLE)

    private fun createChannel() {
        val words = uiLocalized()
        val channel = NotificationChannel(
            CHANNEL_ID,
            words.getString(R.string.dj_playback_channel_name),
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = words.getString(R.string.dj_playback_channel_description)
            setSound(null, null)
            enableVibration(false)
            setShowBadge(false)
        }
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }

    companion object {
        private const val CHANNEL_ID = "sgt_dj_playback"
        internal const val NOTIFICATION_ID = ForegroundNotificationIds.DJ_PLAYBACK
        private const val ACTION_PLAY = "dev.screengoated.toolbox.dj.PLAY"
        private const val ACTION_PAUSE = "dev.screengoated.toolbox.dj.PAUSE"
        private const val ACTION_STOP = "dev.screengoated.toolbox.dj.STOP"

        @SuppressLint("StaticFieldLeak") // Cleared when the service ends.
        private var running: DjPlaybackService? = null

        /** Shows what the open DJ plays now. */
        internal fun show(context: Context) {
            running?.publish() ?: tryStartForegroundService(
                context,
                Intent(context, DjPlaybackService::class.java),
                "SGT-DJ",
            )
        }

        /** A service that is still starting sees by itself that the DJ is closed. */
        internal fun hide() {
            running?.finish()
        }
    }
}
