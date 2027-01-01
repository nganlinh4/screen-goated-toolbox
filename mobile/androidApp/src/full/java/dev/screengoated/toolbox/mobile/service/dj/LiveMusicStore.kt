package dev.screengoated.toolbox.mobile.service.dj

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.security.MessageDigest

/** The phone does not have this much room left. */
internal class NoRoomException(val missingBytes: Long) : IOException("Not enough free space")

/**
 * Keeps the music engine in [root], one folder for each version. Files come one by one, straight out of
 * the published archive, so a stopped download goes on where it was and never needs the room twice.
 */
internal class LiveMusicStore(
    private val root: File,
    private val contract: LiveMusicContract,
    private val freeBytes: () -> Long,
    private val now: () -> Long = System::currentTimeMillis,
    /** Opens the archive from one byte to the end of a file. */
    private val open: (from: Long, bytes: Long) -> InputStream,
) {
    private val home = File(root, contract.version)
    private val seal = File(home, "complete")

    /** As old as the first time that something lay here without being a whole engine for this app. */
    private val idle = File(root, "idle")

    /** The engine, if all of it is here. Every file was checked before it got its name. */
    fun folder(): File? = home.takeIf { seal.isFile && contract.files.all(::isHere) }

    fun sizeBytes(): Long = root.walkBottomUp().filter(File::isFile).sumOf(File::length)

    /**
     * Fetches what is missing of the files that are [wanted]. `progress` gets the bytes of the whole
     * engine that are here, and may throw to stop.
     */
    fun fetch(wanted: (LiveMusicFile) -> Boolean, progress: (Long) -> Unit): File {
        Files.createDirectories(home.toPath())
        idle.delete()
        val missing = contract.files.filter { wanted(it) && !isHere(it) && !adopt(it) }
        val needed = missing.sumOf { it.sizeBytes - partOf(it).length() } + ROOM_TO_BREATHE
        if (freeBytes() < needed) throw NoRoomException(needed - freeBytes())
        var here = contract.files.filter(::isHere).sumOf(LiveMusicFile::sizeBytes)
        progress(here)
        for (file in missing) {
            receive(file) { progress(here + it) }
            here += file.sizeBytes
        }
        return home
    }

    /** Call when everything is here. Older versions have nothing left that is of use. */
    fun finish(): File {
        check(contract.files.all(::isHere)) { "The music engine is not complete" }
        seal.createNewFile()
        root.listFiles()?.filter { it != home }?.forEach(File::deleteRecursively)
        return home
    }

    fun remove() {
        seal.delete()
        root.deleteRecursively()
    }

    /** A stopped download or the engine of an older app waits two weeks for somebody to come back. */
    fun tidy() {
        if (!root.isDirectory || folder() != null) return
        if (idle.createNewFile()) idle.setLastModified(now())
        if (now() - idle.lastModified() > MOST_IDLE_MS) remove()
    }

    private fun isHere(file: LiveMusicFile) = File(home, file.path).length() == file.sizeBytes

    private fun partOf(file: LiveMusicFile) = File(home, "${file.path}.part")

    /** Most of an update is the same as before, so it moves over from the version before. */
    private fun adopt(file: LiveMusicFile): Boolean {
        val old = root.listFiles().orEmpty().filter { it != home }.map { File(it, file.path) }
            .firstOrNull { it.length() == file.sizeBytes && digestOf(it).hex() == file.sha256 } ?: return false
        File(old.parentFile, "complete").delete()
        keep(old, file)
        return true
    }

    private fun receive(file: LiveMusicFile, progress: (Long) -> Unit) {
        val part = partOf(file)
        Files.createDirectories(part.parentFile!!.toPath())
        if (part.length() > file.sizeBytes) part.delete()
        val digest = digestOf(part)
        var have = part.length()
        if (have < file.sizeBytes) {
            FileOutputStream(part, true).use { output ->
                open(file.offset + have, file.sizeBytes - have).use { input ->
                    val buffer = ByteArray(BUFFER_BYTES)
                    while (have < file.sizeBytes) {
                        val read = input.read(buffer, 0, minOf(buffer.size.toLong(), file.sizeBytes - have).toInt())
                        if (read < 0) throw IOException("The download ended too early")
                        output.write(buffer, 0, read)
                        digest.update(buffer, 0, read)
                        have += read
                        progress(have)
                    }
                }
                output.fd.sync()
            }
        }
        if (digest.hex() != file.sha256) {
            part.delete()
            throw IOException("${file.path} arrived damaged")
        }
        keep(part, file)
    }

    /** Only files that were checked get here. Android wants code from outside to be read-only. */
    private fun keep(checked: File, file: LiveMusicFile) {
        val place = File(home, file.path)
        Files.createDirectories(place.parentFile!!.toPath())
        check(checked.setReadOnly()) { "${file.path} cannot be protected" }
        Files.move(checked.toPath(), place.toPath(), ATOMIC_MOVE)
    }

    private fun digestOf(file: File): MessageDigest {
        val digest = MessageDigest.getInstance("SHA-256")
        if (!file.isFile) return digest
        file.inputStream().use { input ->
            val buffer = ByteArray(BUFFER_BYTES)
            while (true) {
                val read = input.read(buffer)
                if (read < 0) return digest
                digest.update(buffer, 0, read)
            }
        }
    }

    private fun MessageDigest.hex() = digest().joinToString("") { "%02x".format(it) }

    private companion object {
        const val BUFFER_BYTES = 256 * 1024
        const val MOST_IDLE_MS = 14L * 24 * 60 * 60 * 1000
        /** A phone without any free space misbehaves everywhere. */
        const val ROOM_TO_BREATHE = 200L * 1024 * 1024
    }
}
