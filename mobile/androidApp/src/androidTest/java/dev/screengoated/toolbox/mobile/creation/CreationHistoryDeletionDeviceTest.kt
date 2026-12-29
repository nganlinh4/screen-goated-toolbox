package dev.screengoated.toolbox.mobile.creation

import android.content.Context
import android.content.ContextWrapper
import android.net.Uri
import android.provider.MediaStore
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.io.File
import java.nio.file.Files
import java.util.UUID
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class CreationHistoryDeletionDeviceTest {
    @Test
    fun changedDownloadProtectsTheEntireSelectionEvenWhenItsSizeIsUnchanged() {
        val app = ApplicationProvider.getApplicationContext<Context>()
        val root = Files.createTempDirectory(app.cacheDir.toPath(), "creation-history").toFile()
        val isolated = object : ContextWrapper(app) {
            override fun getFilesDir(): File = File(root, "files").apply { mkdirs() }
            override fun getCacheDir(): File = File(root, "cache").apply { mkdirs() }
        }
        try {
            verifyBatch(isolated)
        } finally {
            root.deleteRecursively()
        }
    }

    private fun verifyBatch(context: Context) {
        val files = CreationFileStore(context)
        val history = CreationHistoryStore(context, files)
        val tool = CreationTool.IMAGE_TO_SVG
        val outputs = files.outputs
        val token = UUID.randomUUID().toString()
        val original = "<svg xmlns=\"http://www.w3.org/2000/svg\"><title>1</title></svg>"
        val changed = original.replace(">1<", ">2<")
        val managed = File(context.filesDir, "creation/library/$token.svg").canonicalFile
        requireNotNull(managed.parentFile).mkdirs()
        managed.writeText(original)
        val size = managed.length()
        val digest = creationFileSha256(managed)
        val intent = outputs.plan(
            token, "$token.svg", "image/svg+xml", MediaStore.Downloads.EXTERNAL_CONTENT_URI.toString(), emptyList(),
        )
        val pending = outputs.reserve(intent)
        var published: String? = null
        try {
            outputs.populate(intent, pending.handle, pending.identity, managed, size, digest)
            val path = outputs.commit(intent, pending.handle, pending.identity, size, digest)
            published = path
            val first = history.record(
                UUID.randomUUID().toString(), tool, "", managed.absolutePath, managed.name, JsonObject(emptyMap()),
            )
            val last = history.record(token, tool, "", path, intent.finalName, JsonObject(emptyMap()))
            val selected = listOf(first, last)
            val uri = Uri.parse(path)
            fun replace(text: String) {
                requireNotNull(context.contentResolver.openOutputStream(uri, "wt")).use {
                    it.write(text.toByteArray())
                }
            }
            replace(changed)
            assertEquals(size, files.size(path))
            val reservations = CreationHistoryReservations()
            val failure = runCatching { history.delete(selected, reservations) }.exceptionOrNull()
            assertTrue("Unexpected outcome: $failure", failure is IllegalStateException)
            assertEquals(original, managed.readText())
            assertEquals(creationStreamSha256(changed.byteInputStream()), files.sha256(path))
            assertEquals(selected.toSet(), history.list(tool).toSet())

            replace(original)
            val batch = history.delete(selected, reservations)
            batch.throwFirstFailure()
            assertEquals(selected, batch.deleted)
            assertTrue(history.list(tool).isEmpty())
            assertFalse(managed.exists())
            assertFalse(files.exists(path))
        } finally {
            published?.let(outputs::delete) ?: outputs.abort(intent, pending.handle, pending.identity)
        }
    }
}
