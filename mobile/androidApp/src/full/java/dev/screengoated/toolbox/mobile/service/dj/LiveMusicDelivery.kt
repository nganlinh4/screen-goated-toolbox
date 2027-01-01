package dev.screengoated.toolbox.mobile.service.dj

import android.app.ActivityManager
import android.content.Context
import android.os.Build
import android.util.Log
import dev.screengoated.toolbox.mobile.uiassets.UiAssetStores
import java.io.File
import java.io.IOException
import kotlin.coroutines.coroutineContext
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import okhttp3.Request

internal sealed interface LiveMusicStatus {
    /** This phone cannot make the music in time. */
    data object Unable : LiveMusicStatus
    data object Missing : LiveMusicStatus
    data class Getting(val percent: Int) : LiveMusicStatus
    data class Here(val folder: File) : LiveMusicStatus

    /** What has arrived stays, and the next try goes on from there. */
    data class Stopped(val missingBytes: Long?) : LiveMusicStatus
}

/** Brings the music engine onto the phone and takes it away again. A download goes on without a screen. */
internal class LiveMusicDelivery private constructor(private val app: Context) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO.limitedParallelism(1))
    private val contract = app.assets.open(LIVE_MUSIC_CONTRACT).use { LiveMusicContract.parse(it.readBytes().decodeToString()) }
    private val root = rootOf(app)
    private val store = LiveMusicStore(root, contract, { app.noBackupFilesDir.usableSpace }, open = ::openArchive)
    private val memory = app.getSharedPreferences("live_music", Context.MODE_PRIVATE)
    private val mutableStatus = MutableStateFlow(look())
    private var getting: Job? = null

    val status: StateFlow<LiveMusicStatus> = mutableStatus.asStateFlow()
    val downloadBytes: Long = contract.totalBytes

    @Synchronized
    fun get() {
        if (getting?.isActive == true || status.value is LiveMusicStatus.Unable) return
        mutableStatus.value = LiveMusicStatus.Getting(0)
        getting = scope.launch {
            mutableStatus.value = try {
                bring()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                Log.w(TAG, "The music engine could not be fetched", error)
                LiveMusicStatus.Stopped((error as? NoRoomException)?.missingBytes)
            }
        }
    }

    @Synchronized
    fun remove() {
        getting?.cancel()
        scope.launch {
            store.remove()
            mutableStatus.value = look()
        }
    }

    @Synchronized
    private fun tidy() {
        if (getting?.isActive != true) scope.launch { store.tidy() }
    }

    private fun look(): LiveMusicStatus {
        val folder = store.folder()
        return when {
            !mayBeAble() || wasTooSlow() -> LiveMusicStatus.Unable
            folder != null -> LiveMusicStatus.Here(folder)
            else -> LiveMusicStatus.Missing
        }
    }

    /** A phone that was busy with something else may do better another day. */
    private fun wasTooSlow(): Boolean {
        val since = System.currentTimeMillis() - memory.getLong(TOO_SLOW_AT, 0)
        return memory.getString(TOO_SLOW, null) == contract.version && since in 0..1.days.inWholeMilliseconds
    }

    /** The code of the engine is small and comes first, because it can tell whether the rest is worth it. */
    private suspend fun bring(): LiveMusicStatus {
        val folder = fetch { it.path.startsWith("lib/") }
        val reason = LiveMusicEngine.fits(app, folder)
        if (reason != null) {
            Log.i(TAG, "This phone cannot make the music: $reason")
            memory.edit().putString(TOO_SLOW, contract.version).putLong(TOO_SLOW_AT, System.currentTimeMillis()).apply()
            store.remove()
            return LiveMusicStatus.Unable
        }
        fetch { true }
        return LiveMusicStatus.Here(store.finish())
    }

    /** A phone often loses its connection for a moment. */
    private suspend fun fetch(wanted: (LiveMusicFile) -> Boolean): File {
        val job = coroutineContext
        var best = -1L
        var failures = 0
        while (true) {
            try {
                return store.fetch(wanted) { here ->
                    job.ensureActive()
                    if (here > best) failures = 0
                    best = maxOf(best, here)
                    mutableStatus.value = LiveMusicStatus.Getting((here * 100 / contract.totalBytes).toInt())
                }
            } catch (full: NoRoomException) {
                throw full
            } catch (error: IOException) {
                failures += 1
                if (failures > MOST_FAILURES) throw error
                delay((failures * 2).seconds)
            }
        }
    }

    private fun openArchive(from: Long, bytes: Long) = Request.Builder()
        .url(contract.downloadUrl)
        .header("User-Agent", "ScreenGoatedToolbox-LiveMusic")
        .header("Range", "bytes=$from-${from + bytes - 1}")
        .build()
        .let { UiAssetStores.requireHttpClient().newCall(it).execute() }
        .let { response ->
            val range = response.header("Content-Range").orEmpty()
            if (response.code != 206 || !range.startsWith("bytes $from-")) {
                response.close()
                throw IOException("The server answered ${response.code} $range")
            }
            response.body.byteStream()
        }

    /** What can be known without any download. The engine needs these instructions of the processor. */
    private fun mayBeAble(): Boolean {
        val memory = ActivityManager.MemoryInfo().also(app.getSystemService(ActivityManager::class.java)::getMemoryInfo)
        val features = runCatching { File("/proc/cpuinfo").readText() }.getOrDefault("")
        return "arm64-v8a" in Build.SUPPORTED_64_BIT_ABIS && memory.totalMem >= LEAST_MEMORY && hasMatrixCode(features)
    }

    companion object {
        private const val TAG = "SGT-DJ"
        private const val TOO_SLOW = "too_slow_for"
        private const val TOO_SLOW_AT = "too_slow_at"
        private const val MOST_FAILURES = 5
        private const val LEAST_MEMORY = 5_000_000_000L

        @Volatile private var instance: LiveMusicDelivery? = null

        private fun rootOf(context: Context) = File(context.noBackupFilesDir, "live-music")

        /** Call at the start of the app. Without anything to tidy it costs nothing. */
        fun tidySoon(context: Context) {
            if (rootOf(context).exists()) CoroutineScope(Dispatchers.IO).launch { get(context).tidy() }
        }

        fun get(context: Context): LiveMusicDelivery = instance ?: synchronized(this) {
            instance ?: LiveMusicDelivery(context.applicationContext).also { instance = it }
        }
    }
}

/** Every core must have the instructions, because the engine picks its cores itself. */
internal fun hasMatrixCode(cpuinfo: String): Boolean {
    val cores = cpuinfo.lines().filter { it.startsWith("Features") }.map { it.substringAfter(':').trim().split(' ') }
    return cores.isNotEmpty() && cores.all { "i8mm" in it && "asimddp" in it }
}
