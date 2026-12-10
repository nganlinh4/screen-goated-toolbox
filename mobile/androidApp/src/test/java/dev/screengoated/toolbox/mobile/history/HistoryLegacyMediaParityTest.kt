package dev.screengoated.toolbox.mobile.history

import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.NioTestFileTransactionIo
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.Paths
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** Replays `history-ui/legacy-media.json` through the Android repository, startup and media store. */
@OptIn(ExperimentalCoroutinesApi::class)
class HistoryLegacyMediaParityTest {
    @get:Rule val temporaryFolder = TemporaryFolder()
    private val json = Json { ignoreUnknownKeys = true }

    @Test fun sharedLegacyNameCasesMatchOnlyPreProofWriters() {
        fixture().getValue("names").jsonArray.map { it.jsonObject }.forEach { case ->
            val name = case.string("name")!!
            assertEquals(name, case.getValue("legacy").jsonPrimitive.boolean, historyLegacyMediaName(name))
        }
    }

    @Test fun currentWriterMediaIsNeverSwept() {
        val directory = File(temporaryFolder.newFolder(), "media")
        val io = NioTestFileTransactionIo()
        val identity: (Path) -> String = { historyDescriptorTestIdentity(io, it) }
        val store = HistoryMediaStore(directory, identity, historyTestMediaWriter(identity), io)
        val names = HistoryType.entries.map { type -> store.create(type, "bytes".toByteArray()).use { it.name } }
        names.forEach { assertTrue(it, !historyLegacyMediaName(it)) }
        store.sweepLegacy(emptyList())
        assertEquals(names.sorted(), directory.list().orEmpty().sorted())
    }

    @Test fun sharedLegacyMediaCasesMatchAndroid() = runTest {
        cases().filterNot(::hasLink).forEach { replay(it) }
    }

    @Test fun sharedLinkCasesMatchAndroid() = runTest {
        val links = cases().filter(::hasLink)
        assertTrue(links.isNotEmpty())
        assumeTrue("Host cannot create symbolic links", canCreateSymbolicLinks())
        links.forEach { replay(it) }
    }

    private fun TestScope.replay(case: JsonObject) {
        val name = case.string("name")!!
        val root = temporaryFolder.newFolder()
        val paths = HistoryPaths(root, File(root, "history.json"), File(root, "history_settings.json"),
            File(root, "history_media"), false)
        paths.mediaDir.mkdirs()
        val values = case["stored"]?.jsonArray.orEmpty().map { it.jsonObject }
        val items = values.map(::stored)
        items.zip(values).forEach { (item, value) -> create(root, paths.mediaDir, item.mediaPath, value.string("entry") ?: "file") }
        case.strings("files").forEach { create(root, paths.mediaDir, it, "file") }
        case.strings("directories").forEach { create(root, paths.mediaDir, it, "directory") }
        val dispatcher = StandardTestDispatcher(testScheduler)
        when (val startup = case.string("startup")) {
            null -> {
                paths.databaseFile.writeText(json.encodeToString(StoredHistoryDatabase(items = items)))
                val repository = HistoryRepository(historyTestPersistence(paths, json), dispatcher)
                advanceUntilIdle()
                assertNull(name, repository.state.value.storageError)
                case["operation"]?.jsonObject?.let { operation ->
                    when (operation.string("type")) {
                        "delete" -> repository.delete(operation.getValue("id").jsonPrimitive.long)
                        "clear_all" -> repository.clearAll()
                        else -> error("$name: unknown operation $operation")
                    }
                    advanceUntilIdle()
                    assertNull(name, repository.state.value.storageError)
                }
            }
            "load_failed" -> {
                paths.databaseFile.writeText("{")
                val repository = HistoryRepository(historyTestPersistence(paths, json), dispatcher)
                advanceUntilIdle()
                assertTrue(name, repository.state.value.storageUnavailable)
            }
            "retention_commit_failed" -> {
                val overLimit = (1L..11L).map { HistoryItem(it, "timestamp", HistoryType.TEXT, "$it", "") }
                paths.databaseFile.writeText(json.encodeToString(StoredHistoryDatabase(items = overLimit)))
                paths.settingsFile.writeText(json.encodeToString(HistorySettings(maxItems = 10, hasExplicitMaxItems = true)))
                val delegate = historyTestPersistence(paths, json)
                val store = object : HistoryStorage by delegate {
                    override fun saveDatabase(database: StoredHistoryDatabase) = HistoryWriteResult.REJECTED
                }
                val repository = HistoryRepository(store, dispatcher)
                advanceUntilIdle()
                assertEquals(name, HistoryStorageError.WRITE_FAILED, repository.state.value.storageError)
            }
            else -> error("$name: unknown startup $startup")
        }
        case.strings("expected_deleted").forEach { path ->
            assertTrue("$name: $path remains", !Files.exists(entry(paths.mediaDir, path), NOFOLLOW_LINKS))
        }
        case.strings("expected_retained").forEach { path ->
            assertTrue("$name: $path was deleted", Files.exists(entry(paths.mediaDir, path), NOFOLLOW_LINKS))
        }
        val target = File(root, LINK_TARGET)
        if (target.exists()) assertEquals(name, "outside", target.readText())
    }

    private fun create(root: File, media: File, name: String, kind: String) {
        val path = entry(media, name)
        Files.createDirectories(path.parent)
        when (kind) {
            "file" -> Files.write(path, "legacy".toByteArray())
            "directory" -> Files.createDirectory(path)
            "link" -> Files.createSymbolicLink(path, File(root, LINK_TARGET).apply { writeText("outside") }.toPath())
            "missing" -> Unit
            else -> error("Unknown entry $kind")
        }
    }

    private fun canCreateSymbolicLinks(): Boolean {
        val root = temporaryFolder.newFolder().toPath()
        return try {
            Files.createSymbolicLink(root.resolve("link"), Files.createFile(root.resolve("target")))
            true
        } catch (_: IOException) {
            false
        } catch (_: UnsupportedOperationException) {
            false
        }
    }

    private fun stored(value: JsonObject) = HistoryItem(
        id = value.getValue("id").jsonPrimitive.long,
        timestamp = "timestamp",
        itemType = HistoryType.valueOf(value.string("itemType")!!),
        text = value.string("text")!!,
        mediaPath = value.string("mediaPath")!!,
    )

    private fun entry(media: File, name: String): Path = media.toPath().resolve(name).normalize()
    private fun hasLink(case: JsonObject) = case["stored"]?.jsonArray.orEmpty().any { it.jsonObject.string("entry") == "link" }
    private fun cases() = fixture().getValue("cases").jsonArray.map { it.jsonObject }
    private fun JsonObject.string(key: String): String? = this[key]?.jsonPrimitive?.content
    private fun JsonObject.strings(key: String): List<String> = this[key]?.jsonArray.orEmpty().map { it.jsonPrimitive.content }

    private fun fixture(): JsonObject {
        val path = listOf(Paths.get("..", "parity-fixtures"), Paths.get("..", "..", "parity-fixtures"),
            Paths.get("parity-fixtures")).map { it.resolve("history-ui/legacy-media.json") }.first(Files::exists)
        val fixture = json.parseToJsonElement(Files.readAllBytes(path).decodeToString()).jsonObject
        assertEquals(1, fixture.getValue("schema_version").jsonPrimitive.int)
        return fixture
    }

    private companion object {
        const val LINK_TARGET = "link-target.txt"
    }
}
