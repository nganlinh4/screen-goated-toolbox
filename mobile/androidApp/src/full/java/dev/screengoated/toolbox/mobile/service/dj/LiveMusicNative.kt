package dev.screengoated.toolbox.mobile.service.dj

import java.io.File

/** The music engine, `native/live_music_worker`. It is loaded once into a process of its own. */
internal object LiveMusicNative {
    private const val LIBRARY = "lib/arm64-v8a/libsgt_live_music.so"

    fun load(folder: String) = System.load(File(folder, LIBRARY).absolutePath)

    /** Null when this phone is fast enough, and otherwise why not. */
    external fun fits(folder: String): String?

    /** Plays until the host closes its ends. Takes over both file descriptors. */
    external fun run(folder: String, commands: Int, events: Int)
}
