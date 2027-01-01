package dev.screengoated.toolbox.mobile.service.dj

import android.content.ContentResolver
import android.content.ContentValues
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.util.Log
import java.io.Closeable
import java.io.IOException
import java.io.OutputStream
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/** Writes the pictures and recordings of the page into Downloads, piece by piece. */
internal class DjKeeper(
    private val resolver: ContentResolver,
    /** Says for every file whether it is there now. Not called on the main thread. */
    private val answer: (Boolean) -> Unit,
) : Closeable {
    private val writer: ExecutorService = Executors.newSingleThreadExecutor()
    private var open: OpenFile? = null

    fun begin(name: String, bytes: Long) = writer.execute {
        open?.discard()
        open = null
        attempt { open = OpenFile(name, bytes) }
    }

    fun add(piece: ByteArray) = writer.execute {
        val file = open ?: return@execute
        attempt {
            if (!file.add(piece)) return@attempt
            open = null
            answer(true)
        }
    }

    override fun close() {
        writer.execute { open?.discard() }
        writer.shutdown()
    }

    /** After trouble the rest of the file is ignored. */
    private fun attempt(work: () -> Unit) {
        try {
            work()
        } catch (error: Exception) {
            Log.w("SGT-DJ", "The file could not be saved", error)
            open?.discard()
            open = null
            answer(false)
        }
    }

    private inner class OpenFile(name: String, private val bytes: Long) {
        private val place: Uri
        private val output: OutputStream
        private var written = 0L

        init {
            val values = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, djFileName(name))
                put(MediaStore.Downloads.MIME_TYPE, if (name.endsWith(".png")) "image/png" else "audio/x-wav")
                put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
                put(MediaStore.Downloads.IS_PENDING, 1)
            }
            place = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                ?: throw IOException("Downloads took no file")
            output = resolver.openOutputStream(place) ?: throw IOException("Downloads opened no file")
        }

        /** True once the file is complete and everybody can see it. */
        fun add(piece: ByteArray): Boolean {
            written += piece.size
            if (written > bytes) throw IOException("The file is longer than announced")
            output.write(piece)
            if (written < bytes) return false
            output.close()
            resolver.update(place, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
            return true
        }

        fun discard() {
            runCatching { output.close() }
            runCatching { resolver.delete(place, null, null) }
        }
    }
}

/** The page names files after the styles, which can hold anything a person types. */
internal fun djFileName(name: String): String {
    val plain = name.map { if (it in "\\/:*?\"<>|" || it.isISOControl()) ' ' else it }.joinToString("").trim().trimStart('.')
    val ending = if (plain.endsWith(".png")) ".png" else ".wav"
    return plain.removeSuffix(ending).take(120).trim().ifEmpty { "DJ" } + ending
}
