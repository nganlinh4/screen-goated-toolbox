package dev.screengoated.toolbox.mobile.service.dj

import android.content.Context
import android.util.Log
import java.io.Closeable
import java.io.File
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** How the engine stands. The page's words for it are in `promptdj-midi/src/host.ts`. */
internal sealed class DjEngineState(val word: String) {
    data object Missing : DjEngineState("missing")
    data class Getting(val percent: Int) : DjEngineState("getting")

    /** So much room is missing for the download. */
    data class Full(val megabytes: Long) : DjEngineState("full")
    data object Starting : DjEngineState("starting")
    data class Ready(val blockMs: Float) : DjEngineState("ready")
    data object Failed : DjEngineState("failed")

    /** This phone can never make the music in time. */
    data object Unable : DjEngineState("unable")
}

/**
 * Runs the music engine for as long as the DJ is open, as `src/overlay/prompt_dj/music.rs` does on
 * Windows. The page asks for every block of music itself, so a page that stops listening also
 * stops the work.
 */
internal class DjMusic(
    private val context: Context,
    private val delivery: LiveMusicDelivery,
    private val tell: (DjEngineState) -> Unit,
    private val play: (ByteArray) -> Unit,
) : Closeable {
    // One thing after the other, and never on the main thread.
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO.limitedParallelism(1))
    private var engine: LiveMusicEngine? = null

    /** Engines are counted, so that nobody listens to one that is gone. */
    private var number = 0
    private var patience: Job? = null
    private var triedAgain = false
    private var state: DjEngineState = DjEngineState.Missing

    /** An installed engine gets ready while the listener still looks around. */
    fun open() = scope.launch { delivery.status.collect(::follow) }

    /** The listener wants music. `ask` is called when the engine has to be fetched first. */
    fun get(ask: () -> Unit) = scope.launch {
        when (val status = delivery.status.value) {
            is LiveMusicStatus.Here -> if (engine == null) start(status.folder) else tell(state)
            is LiveMusicStatus.Getting, LiveMusicStatus.Unable -> tell(state)
            is LiveMusicStatus.Missing, is LiveMusicStatus.Stopped -> ask()
        }
    }

    /** The listener does not want to fetch the engine now. */
    fun decline() = scope.launch { turn(DjEngineState.Missing) }

    fun send(command: String) = scope.launch {
        try {
            engine?.send(command)
        } catch (error: Exception) {
            fail(error)
        }
    }

    override fun close() {
        scope.launch {
            letGo()
            scope.cancel()
        }
    }

    private fun follow(status: LiveMusicStatus) = when (status) {
        LiveMusicStatus.Unable -> turn(DjEngineState.Unable)
        LiveMusicStatus.Missing -> {
            letGo()
            turn(DjEngineState.Missing)
        }
        is LiveMusicStatus.Getting -> turn(DjEngineState.Getting(status.percent))
        is LiveMusicStatus.Here -> start(status.folder)
        is LiveMusicStatus.Stopped -> turn(
            status.missingBytes?.let { DjEngineState.Full(it / 1_000_000 + 1) } ?: DjEngineState.Failed,
        )
    }

    private fun start(folder: File) {
        letGo()
        val mine = number
        turn(DjEngineState.Starting)
        engine = LiveMusicEngine(context, folder) { said -> scope.launch { if (mine == number) hear(said) } }
        patience = scope.launch {
            delay(START_LIMIT)
            fail(IllegalStateException("The music engine did not get ready"))
        }
    }

    private fun hear(said: Result<DjEvent>) {
        when (val event = said.getOrElse { return fail(it) }) {
            is DjEvent.Music -> play(event.message)
            is DjEvent.Failed -> fail(IllegalStateException(event.message))
            is DjEvent.Ready -> {
                patience?.cancel()
                triedAgain = false
                Log.i(TAG, "Music engine ready: ${event.blockMs.toInt()} ms a block")
                turn(DjEngineState.Ready(event.blockMs))
            }
        }
    }

    /** A start gets a second chance, for instance when the process before was still leaving. */
    private fun fail(error: Throwable) {
        if (engine == null) return
        Log.w(TAG, "The music engine stopped", error)
        letGo()
        val here = delivery.status.value as? LiveMusicStatus.Here
        if (here != null && state == DjEngineState.Starting && !triedAgain) {
            triedAgain = true
            start(here.folder)
        } else {
            triedAgain = false
            turn(DjEngineState.Failed)
        }
    }

    private fun letGo() {
        number += 1
        patience?.cancel()
        engine?.close()
        engine = null
    }

    private fun turn(next: DjEngineState) {
        state = next
        tell(next)
    }

    private companion object {
        const val TAG = "SGT-DJ"

        /** A healthy engine needs a few seconds. */
        val START_LIMIT = 60.seconds
    }
}
