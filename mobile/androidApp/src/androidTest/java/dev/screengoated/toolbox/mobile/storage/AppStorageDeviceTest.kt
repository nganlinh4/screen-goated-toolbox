package dev.screengoated.toolbox.mobile.storage

import android.system.Os
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.screengoated.toolbox.mobile.history.HistoryAtomicFiles
import dev.screengoated.toolbox.mobile.history.HistoryItem
import dev.screengoated.toolbox.mobile.history.HistoryPaths
import dev.screengoated.toolbox.mobile.history.HistoryPersistence
import dev.screengoated.toolbox.mobile.history.HistorySettings
import dev.screengoated.toolbox.mobile.history.HistoryType
import dev.screengoated.toolbox.mobile.history.HistoryWriteResult
import dev.screengoated.toolbox.mobile.history.StoredHistoryDatabase
import dev.screengoated.toolbox.mobile.history.historyFileVersion
import dev.screengoated.toolbox.mobile.service.ImageClipboardStore
import dev.screengoated.toolbox.mobile.shared.io.cacheDigest
import dev.screengoated.toolbox.mobile.shared.io.cacheFileIdentity
import dev.screengoated.toolbox.mobile.shared.io.matchesCacheFile
import dev.screengoated.toolbox.mobile.shared.io.readCacheFile
import dev.screengoated.toolbox.mobile.shared.io.regularCachePath
import dev.screengoated.toolbox.mobile.shared.io.writeCacheFile
import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AppStorageDeviceTest {
    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext

    private fun inScratch(parent: File = context.cacheDir, block: (File) -> Unit) {
        val root = Files.createTempDirectory(parent.toPath(), "storage-test").toFile()
        try {
            block(root)
        } finally {
            check(root.deleteRecursively())
        }
    }

    @Test
    fun theActualProfileIncludesPrivateCacheBytes() = inScratch { folder ->
        val marker = File(folder, "sample")
        marker.writeBytes(ByteArray(32 * 1024))
        val usage = runBlocking { measureAppStorage(context) }
        val cache = usage.groups.firstOrNull { it.first == StorageGroup.CACHE }?.second ?: 0
        assertTrue("Private cache missing", cache >= marker.length())
        assertFalse("The test profile has no inaccessible app files", usage.partial)
    }

    @Test
    fun historyPublishesAndReopensInThePrivateProfile() = inScratch { folder ->
        val file = File(folder, "history/settings.json")
        HistoryAtomicFiles().use { files ->
            assertEquals(null, files.read(file))
            assertEquals(HistoryWriteResult.COMMITTED, files.write(file, "50"))
        }
        HistoryAtomicFiles().use { files ->
            assertEquals("50", files.read(file))
            assertEquals(HistoryWriteResult.COMMITTED, files.write(file, "25"))
        }
        HistoryAtomicFiles().use { files -> assertEquals("25", files.read(file)) }
    }

    @Test
    fun mediaAndLimitsRoundTripInPrivateStorage() = inScratch { exerciseHistory(it) }

    @Test
    fun mediaAndLimitsRoundTripInTheAppFilesVolume() = inScratch(checkNotNull(context.getExternalFilesDir(null))) {
        exerciseHistory(it)
    }

    private fun exerciseHistory(root: File) {
        val paths = HistoryPaths(root, File(root, "history.json"), File(root, "settings.json"), File(root, "media"), false)
        val initial = HistorySettings(maxItems = 50, hasExplicitMaxItems = true, maxCreationItems = 60)
        val next = initial.copy(maxItems = 25)
        val bytes = "source".toByteArray()
        val item = HistoryPersistence(paths, Json).use { writer ->
            assertEquals(HistoryWriteResult.COMMITTED, writer.saveSettings(initial))
            writer.createMedia(HistoryType.TEXT, bytes).use { media ->
                val item = HistoryItem(1, "1", HistoryType.TEXT, "result", media.name, media.proof)
                val db = StoredHistoryDatabase(items = listOf(item))
                assertEquals(HistoryWriteResult.COMMITTED, writer.saveDatabase(db))
                item
            }
        }
        HistoryPersistence(paths, Json).use { reader ->
            assertEquals(initial, reader.loadSettings())
            assertEquals(item, reader.loadDatabase().items.single())
            val media = checkNotNull(reader.mediaFile(item))
            assertTrue(bytes.contentEquals(media.readBytes()))
            assertEquals(HistoryWriteResult.COMMITTED, reader.saveSettings(next))
            assertEquals(HistoryWriteResult.COMMITTED, reader.saveDatabase(StoredHistoryDatabase()))
            reader.removeMedia(item)
            assertTrue("Removed entry left media behind", Files.notExists(media.toPath()))
        }
        HistoryPersistence(paths, Json).use { reader ->
            assertEquals(next, reader.loadSettings())
            assertTrue(reader.loadDatabase().items.isEmpty())
        }
    }

    @Test
    fun snapshotsCanReadAndRetireOnlyTheVerifiedBytes() = inScratch { folder ->
        val file = File(folder, "record")
        writeCacheFile(file) { it.writeInt(321) }
        val digest = cacheDigest(file.readBytes())
        assertEquals(321, readCacheFile(file) { input, _ -> input.readInt() })
        assertNotNull(historyFileVersion(file.toPath()))
        writeCacheFile(file) { it.writeInt(654) }
        assertFalse(matchesCacheFile(file, 4, digest, ::cacheFileIdentity))
        assertTrue(matchesCacheFile(file, 4, cacheDigest(file.readBytes()), ::cacheFileIdentity))
        assertFalse(file.exists())
    }

    @Test
    fun clipboardFilePublicationWorksWithoutChangingTheClipboard() = inScratch { folder ->
        val data = byteArrayOf(10, 20, 30)
        var published = false
        assertTrue(ImageClipboardStore.publish(folder, data) { file ->
            { published = file.readBytes().contentEquals(data) }
        })
        assertTrue(published)
    }

    @Test
    fun aLinkUnderThePrivateRootCannotRedirectCacheAccess() = inScratch { folder ->
        val actual = File(folder, "actual").apply { check(mkdir()) }
        val linked = File(folder, "alias")
        Os.symlink(actual.absolutePath, linked.absolutePath)
        try {
            assertFalse(regularCachePath(File(linked, "marker")))
            assertTrue(runCatching { writeCacheFile(File(linked, "marker")) { it.write(1) } }.isFailure)
            HistoryAtomicFiles().use { files ->
                assertEquals(HistoryWriteResult.UNAVAILABLE, files.write(File(linked, "marker"), "50"))
            }
            assertFalse(File(actual, "marker").exists())
            assertTrue(actual.listFiles()?.isEmpty() == true)
        } finally {
            Files.deleteIfExists(linked.toPath())
        }
    }
}
