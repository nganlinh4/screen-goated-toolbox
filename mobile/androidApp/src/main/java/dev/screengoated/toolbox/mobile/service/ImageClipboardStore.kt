package dev.screengoated.toolbox.mobile.service

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.core.content.FileProvider
import dev.screengoated.toolbox.mobile.shared.io.cacheDigest
import dev.screengoated.toolbox.mobile.shared.io.cacheFileIdentity
import dev.screengoated.toolbox.mobile.shared.io.matchesCacheFile
import dev.screengoated.toolbox.mobile.shared.io.regularCachePath
import java.io.File
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.StandardOpenOption.CREATE_NEW
import java.nio.file.StandardOpenOption.WRITE
import java.util.UUID

internal object ImageClipboardStore {
    private const val MAX_FILES = 64
    private const val MAX_BYTES = 128L * 1024 * 1024
    // Android exposes only the newest primary clip; these newest files are never evicted so a
    // paste (or clipboard-history app) still reading a recent URI keeps its bytes.
    private const val PROTECTED_NEWEST = 8
    private val owned = Regex("image-[0-9]{20}-[a-f0-9]{32}-([a-f0-9]{64})[.]png")

    @Synchronized
    fun publish(
        directory: File,
        bytes: ByteArray,
        identity: (Path) -> String? = ::cacheFileIdentity,
        prepare: (File) -> () -> Unit,
    ): Boolean {
        if (bytes.size.toLong() > MAX_BYTES) return false
        var file: File? = null
        var publishing = false
        return try {
            if (!regularCachePath(directory) || (!directory.isDirectory && !directory.mkdirs())) return false
            val existing = (directory.listFiles() ?: return false)
                .filter { owned.matches(it.name) && Files.isRegularFile(it.toPath(), NOFOLLOW_LINKS) }
                .sortedWith(compareBy(File::lastModified, File::getName))
            if (!evictOldestUntilFits(existing, bytes.size.toLong(), identity)) return false
            // The zero-padded monotonic prefix orders copies made within one timestamp tick.
            val stamp = System.nanoTime().toULong().toString().padStart(20, '0')
            val nonce = UUID.randomUUID().toString().replace("-", "")
            val created = File(directory, "image-$stamp-$nonce-${cacheDigest(bytes)}.png")
            Files.newOutputStream(created.toPath(), CREATE_NEW, WRITE, NOFOLLOW_LINKS).use {
                file = created
                it.write(bytes)
            }
            val publish = prepare(created)
            // Once publication starts, a thrown exception cannot prove that the
            // system did not accept the URI. Retain that file conservatively.
            publishing = true
            publish()
            true
        } catch (_: Exception) {
            if (!publishing) file?.delete()
            false
        }
    }

    /** Evicts the oldest files, never the newest few, until one more file fits both limits. */
    private fun evictOldestUntilFits(
        oldestFirst: List<File>,
        incoming: Long,
        identity: (Path) -> String?,
    ): Boolean {
        var used = oldestFirst.sumOf(File::length)
        var count = oldestFirst.size
        fun fits() = count < MAX_FILES && used <= MAX_BYTES - incoming
        if (fits()) return true
        if (oldestFirst.takeLast(PROTECTED_NEWEST).sumOf(File::length) > MAX_BYTES - incoming) return false
        for (oldest in oldestFirst.dropLast(PROTECTED_NEWEST)) {
            val digest = owned.matchEntire(oldest.name)?.groupValues?.get(1) ?: continue
            val size = oldest.length()
            if (size > MAX_BYTES || !matchesCacheFile(oldest, size, digest, identity)) continue
            used -= size
            count--
            if (fits()) return true
        }
        return false
    }
}

internal fun publishImageClipboard(context: Context, manager: ClipboardManager, bytes: ByteArray): Boolean =
    ImageClipboardStore.publish(File(context.cacheDir, "clipboard-images"), bytes) { file ->
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        val clip = ClipData.newUri(context.contentResolver, "SGT Image", uri)
        val publishClip: () -> Unit = { manager.setPrimaryClip(clip) }
        publishClip
    }
