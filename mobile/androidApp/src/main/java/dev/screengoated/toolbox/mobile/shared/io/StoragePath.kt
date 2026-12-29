package dev.screengoated.toolbox.mobile.shared.io

import android.content.Context
import java.io.IOException
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.NoSuchFileException
import java.nio.file.Path
import java.nio.file.attribute.BasicFileAttributes

// The platform may route the current user through a system-owned symlink.
// Only the framework's dataDir establishes this boundary, never a caller's file.
@Volatile private var privateRoot: Path? = null

internal fun initializePrivateStorage(context: Context) {
    privateRoot = context.dataDir.toPath().toAbsolutePath().normalize()
}

internal fun storageWalkRoot(target: Path): Path {
    if (!target.isAbsolute || target != target.normalize()) throw IOException("Non-normalized storage path")
    return privateRoot?.takeIf { target.startsWith(it) } ?: target.root ?: throw IOException("Missing storage root")
}

internal fun requireStoragePath(path: Path, directory: Boolean = false) {
    val target = path.toAbsolutePath()
    val root = storageWalkRoot(target)
    var current = root
    // Inspect top-down to avoid even a metadata read through a redirected parent.
    while (true) {
        val info = try {
            Files.readAttributes(current, BasicFileAttributes::class.java, NOFOLLOW_LINKS)
        } catch (missing: NoSuchFileException) {
            if (current == root) throw missing
            // A fresh install may still need to create the rest of the path.
            return
        }
        val last = current == target
        val needsDirectory = !last || directory || current == root
        if (info.isSymbolicLink || info.isOther || (!info.isDirectory && (needsDirectory || !info.isRegularFile))) {
            throw IOException("Unexpected storage entry")
        }
        if (last) return
        current = current.resolve(target.getName(current.nameCount))
    }
}
