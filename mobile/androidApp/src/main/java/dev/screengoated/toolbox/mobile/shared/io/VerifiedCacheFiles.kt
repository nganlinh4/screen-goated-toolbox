package dev.screengoated.toolbox.mobile.shared.io

import android.system.Os
import android.system.OsConstants
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import java.nio.file.attribute.BasicFileAttributes
import java.security.MessageDigest

private fun ByteArray.toHex(): String = joinToString("") { "%02x".format(it) }

internal fun cacheDigest(bytes: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(bytes).toHex()

// Private component caches only. Reject a redirected parent as well as a
// redirected leaf. Treat unverifiable entries as occupied, never disposable.
internal fun regularCachePath(file: File): Boolean = try {
    requireStoragePath(file.toPath())
    true
} catch (_: IOException) {
    false
} catch (_: SecurityException) {
    false
}

internal fun <T> readCacheFile(file: File, read: (DataInputStream, Long) -> T): T {
    val path = file.toPath()
    require(regularCachePath(file) && Files.isRegularFile(path, NOFOLLOW_LINKS))
    return DataInputStream(Files.newInputStream(path, NOFOLLOW_LINKS)).use { input ->
        read(input, Files.size(path))
    }
}

internal fun InputStream.readExactBytes(size: Int): ByteArray {
    val bytes = ByteArray(size)
    DataInputStream(this).readFully(bytes)
    if (read() != -1) throw IOException("Unexpected trailing data")
    return bytes
}

internal fun writeCacheFile(file: File, write: (DataOutputStream) -> Unit) {
    val parent = requireNotNull(file.parentFile).toPath()
    require(regularCachePath(file))
    Files.createDirectories(parent)
    require(regularCachePath(file))
    val temporary = Files.createTempFile(parent, file.name, ".partial")
    try {
        FileOutputStream(temporary.toFile()).use { stream ->
            val output = DataOutputStream(stream)
            write(output)
            output.flush()
            stream.fd.sync()
        }
        Files.move(temporary, file.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
    } finally {
        Files.deleteIfExists(temporary)
    }
}

internal fun cacheFileIdentity(path: Path): String? = runCatching {
    val stat = Os.lstat(path.toString())
    if (OsConstants.S_ISREG(stat.st_mode)) "${stat.st_dev}:${stat.st_ino}" else null
}.getOrNull()

/** Deletion additionally requires a stable device and inode across the digest check. */
internal fun matchesCacheFile(
    file: File,
    size: Long,
    sha256: String,
    removeWithIdentity: ((Path) -> String?)? = null,
): Boolean {
    return try {
        val path = file.toPath()
        fun attributes() = Files.readAttributes(path, BasicFileAttributes::class.java, NOFOLLOW_LINKS)
        if (!regularCachePath(file)) return false
        val before = attributes()
        if (!before.isRegularFile || before.size() != size) return false
        val identity = if (removeWithIdentity != null) removeWithIdentity(path) ?: return false else null
        val digest = MessageDigest.getInstance("SHA-256")
        Files.newInputStream(path, NOFOLLOW_LINKS).use { input ->
            val buffer = ByteArray(32 * 1024)
            var remaining = size
            while (remaining > 0) {
                val n = input.read(buffer, 0, minOf(remaining, buffer.size.toLong()).toInt())
                if (n <= 0) return false
                digest.update(buffer, 0, n)
                remaining -= n
            }
            if (input.read() != -1) return false
        }
        if (digest.digest().toHex() != sha256) return false
        if (!regularCachePath(file)) return false
        val after = attributes()
        if (!after.isRegularFile || after.size() != size || before.fileKey() != after.fileKey() ||
            before.lastModifiedTime() != after.lastModifiedTime() || before.creationTime() != after.creationTime()
        ) return false
        if (removeWithIdentity != null) {
            if (removeWithIdentity(path) != identity) return false
            Files.delete(path)
        }
        true
    } catch (_: IOException) {
        false
    } catch (_: SecurityException) {
        false
    }
}
