package dev.screengoated.toolbox.mobile.service.dj

import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.security.MessageDigest
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class LiveMusicStoreTest {
    @get:Rule val temporary = TemporaryFolder()
    private val opened = mutableListOf<Pair<Long, Long>>()

    private fun sha(bytes: ByteArray) =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    /** An archive with a few bytes of its own before every file. */
    private inner class Published(val contents: Map<String, ByteArray>) {
        val archive = contents.values.fold(ByteArray(0)) { all, file -> all + ByteArray(7) + file }
        val json: String
        init {
            var at = 0L
            val files = JSONArray()
            for ((path, bytes) in contents) {
                at += 7
                files.put(JSONObject().put("path", path).put("offset", at).put("sizeBytes", bytes.size).put("sha256", sha(bytes)))
                at += bytes.size
            }
            val asset = "sgt-live-music-android-arm64-${sha(archive).take(16)}.zip"
            json = JSONObject().put("schemaVersion", 1).put("id", "android-live-music").put("asset", asset)
                .put("downloadUrl", "https://github.com/nganlinh4/screen-goated-toolbox/releases/download/sgt-runtime-bundles/$asset")
                .put("sizeBytes", archive.size).put("sha256", sha(archive)).put("files", files).toString()
        }
        val contract = LiveMusicContract.parse(json)
    }

    private fun store(
        published: Published,
        free: Long = Long.MAX_VALUE,
        now: () -> Long = System::currentTimeMillis,
        open: (Long, Long) -> InputStream = { from, bytes ->
            ByteArrayInputStream(published.archive, from.toInt(), bytes.toInt())
        },
    ) = LiveMusicStore(File(temporary.root, "live-music"), published.contract, { free }, now) { from, bytes ->
        opened += from to bytes
        open(from, bytes)
    }

    private val first = Published(
        mapOf("lib/engine.so" to ByteArray(300) { it.toByte() }, "models/big.bin" to ByteArray(900_000) { (it * 31).toByte() }),
    )

    @Test
    fun theCodeComesFirstAndTheEngineIsHereOnlyWhenComplete() {
        val store = store(first)
        assertNull(store.folder())
        store.fetch({ it.path.startsWith("lib/") }) {}
        assertEquals(listOf(7L to 300L), opened)
        assertNull(store.folder())
        val steps = mutableListOf<Long>()
        store.fetch({ true }, steps::add)
        assertEquals(300L, steps.first())
        assertEquals(900_300L, steps.last())
        assertNull(store.folder())
        store.finish()
        val folder = store.folder()!!
        for ((path, bytes) in first.contents) {
            assertArrayEquals(bytes, File(folder, path).readBytes())
            assertFalse(File(folder, path).canWrite())
        }
        store.remove()
        assertNull(store.folder())
        assertEquals(0L, store.sizeBytes())
    }

    @Test
    fun aStoppedDownloadGoesOnWhereItWas() {
        val broken = store(first) { from, bytes ->
            ByteArrayInputStream(first.archive, from.toInt(), minOf(bytes.toInt(), 400_000))
        }
        assertThrows(IOException::class.java) { broken.fetch({ true }) {} }
        opened.clear()
        val store = store(first)
        store.fetch({ true }) {}
        assertEquals(listOf(7L + 300 + 7 + 400_000 to 500_000L), opened)
        assertNotNull(store.finish())
    }

    @Test
    fun damagedBytesNeverGetAName() {
        val damaged = store(first) { _, bytes -> ByteArrayInputStream(ByteArray(bytes.toInt())) }
        assertThrows(IOException::class.java) { damaged.fetch({ true }) {} }
        assertEquals(0L, damaged.sizeBytes())
    }

    @Test
    fun anUpdateTakesWhatStayedTheSame() {
        store(first).apply { fetch({ true }) {} }.finish()
        opened.clear()
        val second = Published(first.contents + ("lib/engine.so" to ByteArray(310) { 5 }))
        val store = store(second)
        assertNull(store.folder())
        store.fetch({ true }) {}
        store.finish()
        assertEquals(listOf(7L to 310L), opened)
        assertEquals(listOf(second.contract.version), File(temporary.root, "live-music").list()!!.toList())
    }

    @Test
    fun whatNobodyComesBackForIsGoneAfterTwoWeeks() {
        val day = 24L * 60 * 60 * 1000
        var now = 1_800_000_000_000
        val store = store(first, now = { now })
        store.tidy()
        store.fetch({ it.path.startsWith("lib/") }) {}
        store.tidy()
        now += 13 * day
        store.tidy()
        assertTrue(store.sizeBytes() > 0)
        // Somebody came back, so the two weeks begin again.
        store.fetch({ it.path.startsWith("lib/") }) {}
        now += 2 * day
        store.tidy()
        assertTrue(store.sizeBytes() > 0)
        now += 15 * day
        store.tidy()
        assertEquals(0L, store.sizeBytes())

        store.fetch({ true }) {}
        store.finish()
        now += 400 * day
        store.tidy()
        assertNotNull(store.folder())
    }

    @Test
    fun aFullPhoneIsToldBeforeAnythingIsFetched() {
        val full = store(first, free = 1_000)
        val error = assertThrows(NoRoomException::class.java) { full.fetch({ true }) {} }
        assertTrue(error.missingBytes > 900_000)
        assertTrue(opened.isEmpty())
    }

    @Test
    fun contractsOutsideTheReleaseChannelOrTheirArchiveAreRefused() {
        fun refuses(change: (JSONObject) -> Unit) {
            val json = JSONObject(first.json).also(change).toString()
            assertThrows(json, IllegalArgumentException::class.java) { LiveMusicContract.parse(json) }
        }
        refuses { it.put("downloadUrl", "https://example.com/${it.getString("asset")}") }
        refuses { it.put("asset", "other.zip") }
        refuses { it.getJSONArray("files").getJSONObject(0).put("path", "../engine.so") }
        refuses { it.getJSONArray("files").getJSONObject(0).put("path", "models/big.bin") }
        refuses { it.getJSONArray("files").getJSONObject(1).put("offset", 20) }
        refuses { it.getJSONArray("files").getJSONObject(1).put("sizeBytes", 9_000_000) }
    }
}
