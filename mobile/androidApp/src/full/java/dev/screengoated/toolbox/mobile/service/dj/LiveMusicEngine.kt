package dev.screengoated.toolbox.mobile.service.dj

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.DeadObjectException
import android.os.IBinder
import android.os.ParcelFileDescriptor
import android.os.RemoteException
import java.io.Closeable
import java.io.DataInputStream
import java.io.File
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout

/** One running engine process. Closing it ends the process. */
internal class LiveMusicEngine(
    private val context: Context,
    folder: File,
    /** Gets everything the engine says, in order, and then why it says no more. */
    private val hear: (Result<DjEvent>) -> Unit,
) : Closeable {
    private val commandPipe = ParcelFileDescriptor.createPipe()
    private val eventPipe = ParcelFileDescriptor.createPipe()
    private val commands = ParcelFileDescriptor.AutoCloseOutputStream(commandPipe[1])

    private val handed = AtomicBoolean(false)

    private val connection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            // Android starts the process of a bound service again. That one has nothing to play.
            if (!handed.compareAndSet(false, true)) return
            try {
                ILiveMusic.Stub.asInterface(service).play(folder.absolutePath, commandPipe[0], eventPipe[1])
            } catch (_: RemoteException) {
                // The process is gone, and the closed pipe below says so.
            }
            closeEngineEnds()
        }

        override fun onServiceDisconnected(name: ComponentName) = closeEngineEnds()
    }

    init {
        thread(name = "dj-events", isDaemon = true) { listen() }
        if (!connect(context, connection)) closeEngineEnds()
    }

    /** May wait for an engine that is busy, so never on the main thread. */
    fun send(command: String) = DjWire.writeCommand(commands, command)

    override fun close() {
        runCatching { context.unbindService(connection) }
        closeEngineEnds()
        // The engine leaves when nobody sends commands any more.
        runCatching { commands.close() }
    }

    /** Once the engine has its ends, only it may hold them open. */
    private fun closeEngineEnds() {
        commandPipe[0].close()
        eventPipe[1].close()
    }

    private fun listen() {
        DataInputStream(ParcelFileDescriptor.AutoCloseInputStream(eventPipe[0]).buffered(DjWire.BLOCK_BYTES)).use { events ->
            try {
                while (true) hear(Result.success(DjWire.readEvent(events)))
            } catch (error: IOException) {
                hear(Result.failure(error))
            }
        }
    }

    companion object {
        private fun connect(context: Context, connection: ServiceConnection): Boolean = context.bindService(
            Intent(context, LiveMusicService::class.java),
            connection,
            Context.BIND_AUTO_CREATE or Context.BIND_IMPORTANT,
        )

        /** Null when this phone is fast enough, and otherwise why not. Takes about a second. */
        suspend fun fits(context: Context, folder: File): String? {
            val engine = CompletableDeferred<ILiveMusic>()
            val connection = object : ServiceConnection {
                override fun onServiceConnected(name: ComponentName, service: IBinder) {
                    engine.complete(ILiveMusic.Stub.asInterface(service))
                }

                override fun onServiceDisconnected(name: ComponentName) = Unit
            }
            return try {
                check(connect(context, connection)) { "The process of the music engine did not start" }
                val service = withTimeout(CONNECT_LIMIT) { engine.await() }
                withContext(Dispatchers.IO) { service.fits(folder.absolutePath) }
            } catch (broken: DeadObjectException) {
                "the engine broke down: $broken"
            } finally {
                context.unbindService(connection)
            }
        }

        private val CONNECT_LIMIT = 20.seconds
    }
}
