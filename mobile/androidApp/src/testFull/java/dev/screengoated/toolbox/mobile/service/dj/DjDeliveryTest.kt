package dev.screengoated.toolbox.mobile.service.dj

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The app reads exactly the contracts that the build puts into it. */
class DjDeliveryTest {
    private val assets = File("build/generated/djDeliveryAssets").absoluteFile

    @Test
    fun thePageIsTheOneThatWindowsShows() {
        val page = djPageContract(assets.resolve(PAGE_CONTRACT).readBytes())
        assertTrue(page.files.any { it.path == "index.html" })
        assertTrue(page.asset.startsWith("prompt-dj-web-"))
    }

    @Test
    fun theEngineComesWithItsLibrary() {
        val engine = LiveMusicContract.parse(assets.resolve(LIVE_MUSIC_CONTRACT).readText())
        assertEquals(1, engine.files.count { it.path == "lib/arm64-v8a/libsgt_live_music.so" })
    }
}
