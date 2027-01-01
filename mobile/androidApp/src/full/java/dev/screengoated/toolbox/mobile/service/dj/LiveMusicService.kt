package dev.screengoated.toolbox.mobile.service.dj

import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.os.ParcelFileDescriptor
import android.os.Process
import android.util.Log
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/**
 * Runs the music engine in a process of its own. The engine needs a lot of memory, and the end of
 * the process is what gives all of it back. So a process works once.
 */
class LiveMusicService : Service() {
    private val used = AtomicBoolean(false)

    private val binder = object : ILiveMusic.Stub() {
        override fun fits(folder: String): String? {
            check(used.compareAndSet(false, true)) { "This process is used already" }
            LiveMusicNative.load(folder)
            return LiveMusicNative.fits(folder)
        }

        override fun play(folder: String, commands: ParcelFileDescriptor, events: ParcelFileDescriptor) {
            if (!used.compareAndSet(false, true)) {
                commands.close()
                events.close()
                return
            }
            thread(name = "live-music") {
                try {
                    LiveMusicNative.load(folder)
                    LiveMusicNative.run(folder, commands.detachFd(), events.detachFd())
                } catch (error: Throwable) {
                    // The host sees its pipe close.
                    Log.e("SGT-DJ", "The music engine could not start", error)
                }
                Process.killProcess(Process.myPid())
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder = binder

    /** Nobody is connected any more. */
    override fun onDestroy() {
        super.onDestroy()
        Process.killProcess(Process.myPid())
    }
}
