package dev.screengoated.toolbox.mobile.history

import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.FileFingerprint
import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.FileObjectId
import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.FileTransactionIo
import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.NioTestFileTransactionIo
import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.TransactionDirectory
import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.TransactionFile
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.nio.file.Files
import java.nio.file.Paths
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** Replays `history-ui/media-namespace-races.json` through the Android removal, open and provider gates. */
class HistoryMediaNamespaceRaceParityTest {
    @get:Rule val temporaryFolder = TemporaryFolder()

    @Test fun sharedMediaNamespaceRaceCasesMatchAndroid() {
        val fixture = listOf(Paths.get("..", "parity-fixtures"), Paths.get("..", "..", "parity-fixtures"),
            Paths.get("parity-fixtures")).map { it.resolve("history-ui/media-namespace-races.json") }.first(Files::exists)
        val contract = Json.parseToJsonElement(Files.readAllBytes(fixture).decodeToString()).jsonObject
        assertEquals(1, contract.getValue("schema_version").jsonPrimitive.int)
        contract.getValue("cases").jsonArray.forEach { element ->
            val case = element.jsonObject
            val name = case.string("name")!!
            val observed = when (name) {
                "changed_bytes_before_removal", "identical_bytes_before_removal" -> removal(case.replacement())
                "replacement_before_retirement_move", "identical_replacement_before_retirement_move" ->
                    retirement(case.replacement(), reoccupy = false)
                "replacement_name_reoccupied_before_restore" -> retirement(case.replacement(), reoccupy = true)
                "changed_bytes_before_open" -> replacedBeforeProviderOpen(case.replacement(), "not_opened")
                "stale_item_open", "ambiguous_id_open", "unavailable_storage_open" -> resolveOpen(case.string("item_state")!!)
                "descriptor_replaced_before_verification" -> replacedBeforeProviderOpen(case.replacement(), "rejected_and_closed")
                "snapshot_changes_before_handoff" -> staleSnapshotHandoff()
                "snapshot_changes_during_handoff" -> publicationDuringHandoff()
                "item_metadata_changes_after_grant" -> changedRecordAfterGrant()
                "legacy_open_proof" -> legacyOpenProof()
                "changed_media_before_prepare" -> changedBeforePrepare()
                else -> throw AssertionError("No Android scenario for $name")
            }
            assertEquals(name, case.string("expected_replacement") ?: case.string("expected"), observed)
        }
    }

    private inner class Media {
        val root: File = temporaryFolder.newFolder()
        val directory = File(root, "media").apply { mkdirs() }
        val file = File(directory, "source.txt").apply { writeText(OWNED) }
        val original = File(root, "original.txt")
        val delegate = NioTestFileTransactionIo()
        var openFiles = 0
        val io = object : FileTransactionIo by delegate {
            override fun file(parent: TransactionDirectory, name: String, create: Boolean): TransactionFile? {
                val opened = delegate.file(parent, name, create) ?: return null
                openFiles++
                return object : TransactionFile by opened {
                    override fun close() { try { opened.close() } finally { openFiles-- } }
                }
            }
        }
        val identity = { path: java.nio.file.Path -> historyDescriptorTestIdentity(delegate, path) }
        val proof = HistoryMediaProof(identity(file.toPath()), OWNED.length.toLong(), historyDigest(OWNED.toByteArray()))
        val item = HistoryItem(7, "timestamp", HistoryType.TEXT, "current", file.name, proof)

        /** Moves the observed object aside and installs a new object at its name. */
        fun replace(content: String) {
            Files.move(file.toPath(), original.toPath())
            file.writeText(content)
            delegate.replaceIdentity(file.path)
        }

        fun repository(items: List<HistoryItem> = listOf(item), loadFails: Boolean = false): HistoryRepository {
            val paths = HistoryPaths(root, File(root, "history.json"), File(root, "settings.json"), directory, false)
            val persistence = HistoryPersistence(paths, Json, identity, historyTestMediaWriter(identity), io)
            val storage = object : HistoryStorage by persistence {
                override fun loadDatabase(): StoredHistoryDatabase =
                    if (loadFails) throw IOException("unreadable") else StoredHistoryDatabase(items = items)
            }
            return HistoryRepository(storage, deferStartupPrune = true)
        }

        /** Mirrors HistoryMediaProvider.openFile: verify the descriptor, then admit its handoff. */
        fun providerOpen(repository: HistoryRepository, snapshot: HistoryUiState, granted: HistoryMediaProof): String? {
            val (device, inode) = granted.identity.split(':').map(String::toLong)
            return HistoryDirectoryRoute(io, directory.toPath()).use { route ->
                openVerifiedHistoryMedia(io, route, item.mediaPath, FileObjectId(device, inode),
                    FileFingerprint(granted.size, granted.sha256), granted.size.toInt()).use {
                    repository.admitMediaOpen(snapshot) { "descriptor" }
                }
            }
        }
    }

    private fun removal(replacement: String): String {
        val media = Media()
        media.replace(replacement)
        HistoryMediaStore(media.directory, media.identity, fileIo = media.io).remove(media.item)
        val kept = media.file.exists() && media.file.readText() == replacement && media.original.readText() == OWNED
        return if (kept) "preserved" else "deleted"
    }

    private fun retirement(replacement: String, reoccupy: Boolean): String {
        val media = Media()
        var moves = 0
        media.delegate.beforeMove = { if (++moves == 1) media.replace(replacement) }
        media.delegate.afterMove = {
            if (reoccupy && moves == 1) {
                media.file.writeText(OTHER)
                media.delegate.replaceIdentity(media.file.path)
            }
        }
        HistoryMediaStore(media.directory, media.identity, fileIo = media.io).remove(media.item)
        assertEquals(OWNED, media.original.readText())
        val retired = File(media.root, ".history-retired").listFiles().orEmpty()
        return when {
            retired.isEmpty() && media.file.exists() && media.file.readText() == replacement -> "restored"
            retired.singleOrNull()?.readText() == replacement && media.file.readText() == OTHER ->
                "preserved_in_retirement_slot"
            else -> "lost"
        }
    }

    private fun replacedBeforeProviderOpen(replacement: String, rejected: String): String {
        val media = Media()
        val repository = media.repository()
        val granted = requireNotNull(repository.mediaProofForOpen(media.item)) { "Current item did not prepare" }
        media.replace(replacement)
        val retained = media.openFiles
        val opened = try {
            media.providerOpen(repository, repository.state.value, granted)
        } catch (_: IOException) {
            null
        }
        return when {
            opened != null -> "opened"
            media.openFiles != retained -> "rejected_but_open"
            else -> rejected
        }
    }

    private fun resolveOpen(itemState: String): String {
        val media = Media()
        val (repository, requested) = when (itemState) {
            "stale" -> media.repository() to media.item.copy(text = "stale")
            "duplicate_id" -> media.repository(listOf(media.item, media.item.copy(text = "duplicate"))) to media.item
            "unavailable" -> media.repository(loadFails = true) to media.item
            else -> throw AssertionError("Unknown item state $itemState")
        }
        return if (repository.mediaProofForOpen(requested) == null) "rejected" else "opened"
    }

    private fun staleSnapshotHandoff(): String {
        val media = Media()
        val repository = media.repository()
        val granted = requireNotNull(repository.mediaProofForOpen(media.item))
        val snapshot = repository.state.value
        repository.completeDeferredStartup()
        repository.updateMaxItems(20)
        runBlocking { withTimeout(5_000) { repository.state.first { it.maxItems == 20 } } }
        // Persistence retains its own database/settings descriptors; count only the open attempt's.
        val retained = media.openFiles
        val opened = media.providerOpen(repository, snapshot, granted)
        return when {
            opened != null -> "handed_off"
            media.openFiles != retained -> "rejected_but_open"
            else -> "rejected_and_closed"
        }
    }

    private fun publicationDuringHandoff(): String {
        val media = Media()
        val repository = media.repository()
        repository.completeDeferredStartup()
        repository.updateMaxItems(30)
        runBlocking { withTimeout(5_000) { repository.state.first { it.maxItems == 30 } } }
        val snapshot = repository.state.value
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        val attempted = CountDownLatch(1)
        val workers = Executors.newFixedThreadPool(2)
        try {
            val handoff = workers.submit<String?> {
                repository.admitMediaOpen(snapshot) {
                    entered.countDown()
                    check(release.await(5, TimeUnit.SECONDS))
                    "descriptor"
                }
            }
            assertTrue(entered.await(5, TimeUnit.SECONDS))
            val mutation = workers.submit {
                attempted.countDown()
                repository.updateMaxItems(20)
            }
            assertTrue(attempted.await(5, TimeUnit.SECONDS))
            Thread.sleep(200) // Give the persistence worker time to reach state publication.
            val publishedDuringHandoff = repository.state.value !== snapshot
            release.countDown()
            val descriptor = handoff.get(5, TimeUnit.SECONDS)
            mutation.get(5, TimeUnit.SECONDS)
            runBlocking { withTimeout(5_000) { repository.state.first { it.maxItems == 20 } } }
            return if (descriptor != null && !publishedDuringHandoff) "publication_after_handoff" else "published_during_handoff"
        } finally {
            release.countDown()
            workers.shutdownNow()
        }
    }

    private fun changedRecordAfterGrant(): String {
        val media = Media()
        val item = media.item
        val proof = requireNotNull(item.mediaProof)
        // The same path segments HistoryExternalActions.openItem grants.
        val grant = historyMediaRequest(listOf(item.id.toString(), item.mediaPath, proof.identity,
            proof.size.toString(), proof.sha256, historyItemDigest(item)))
        authorizeHistoryMedia(HistoryUiState(items = listOf(item)), grant)
        return try {
            authorizeHistoryMedia(HistoryUiState(items = listOf(item.copy(text = "changed"))), grant)
            "authorized"
        } catch (_: FileNotFoundException) {
            "rejected"
        }
    }

    private fun legacyOpenProof(): String {
        val media = Media()
        val legacy = media.item.copy(mediaProof = null)
        val repository = media.repository(listOf(legacy))
        val retained = media.openFiles
        val observed = repository.mediaProofForOpen(legacy)
        return if (observed == media.proof && media.openFiles == retained) "descriptor_identity_and_content" else "unproved"
    }

    private fun changedBeforePrepare(): String {
        val media = Media()
        val repository = media.repository()
        media.file.writeText("changed")
        return if (repository.mediaProofForOpen(media.item) == null) "rejected" else "prepared"
    }

    private fun JsonObject.string(key: String): String? = this[key]?.jsonPrimitive?.content
    private fun JsonObject.replacement(): String = when (val value = string("replacement")) {
        "owned" -> OWNED
        "foreign" -> "foreign"
        else -> throw AssertionError("Unknown replacement $value")
    }

    private companion object {
        const val OWNED = "owned"
        const val OTHER = "other"
    }
}
