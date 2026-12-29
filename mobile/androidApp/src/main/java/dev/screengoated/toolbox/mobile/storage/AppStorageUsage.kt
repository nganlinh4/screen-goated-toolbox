package dev.screengoated.toolbox.mobile.storage

import android.content.Context
import dev.screengoated.toolbox.mobile.shared.io.regularCachePath
import java.io.File
import java.io.IOException
import java.nio.file.FileVisitResult
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.attribute.BasicFileAttributes
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

internal enum class StorageGroup { LIBRARY, CREATION, TOOLS, BROWSER, CACHE, DIAGNOSTICS, OTHER }

internal data class StorageUsage(
    val groups: List<Pair<StorageGroup, Long>>,
    val partial: Boolean,
) {
    val total: Long = groups.sumOf { it.second }
}

internal suspend fun measureAppStorage(context: Context): StorageUsage = withContext(Dispatchers.IO) {
    val external = runCatching { context.getExternalFilesDir(null) }.getOrNull()
    measureStorage(context.dataDir, external) { ensureActive() }
}

private const val DIAGNOSTICS = "phone-control-diagnostics"

private fun category(path: Path): StorageGroup {
    val folder = path.getName(0).toString()
    val name = if (path.nameCount > 1) path.getName(1).toString() else ""
    return when {
        folder == "app_webview" || folder.startsWith("app_webview_") -> StorageGroup.BROWSER
        folder == "cache" || folder == "code_cache" -> StorageGroup.CACHE
        folder == "no_backup" && name == "ui-assets" -> StorageGroup.TOOLS
        folder != "files" -> StorageGroup.OTHER
        name == "history" -> StorageGroup.LIBRARY
        name == DIAGNOSTICS -> StorageGroup.DIAGNOSTICS
        name == "creation" && path.nameCount > 2 && path.getName(2).toString() == "runtime" -> StorageGroup.TOOLS
        name == "creation" -> StorageGroup.CREATION
        name in tools -> StorageGroup.TOOLS
        else -> StorageGroup.OTHER
    }
}

private val tools = setOf(
    "ui-assets", "help-assistant", "models", "native-libs",
    "component-update-catalog", "model-feed", "youtubedl-android",
)

/** File lengths only. Never enumerate external exports or follow a link. */
internal fun measureStorage(
    data: File,
    externalFiles: File?,
    budget: Int = 250_000,
    checkpoint: () -> Unit = {},
): StorageUsage {
    val sizes = mutableMapOf<StorageGroup, Long>()
    var partial = externalFiles == null
    var remaining = budget

    fun visit(directory: File, fixed: StorageGroup? = null) {
        if (remaining < 0) return
        val root = directory.toPath()
        try {
            if (!regularCachePath(directory)) {
                partial = true
                return
            }
            if (fixed != null && Files.notExists(root, NOFOLLOW_LINKS)) return
            val visitor = object : SimpleFileVisitor<Path>() {
                private fun step(): FileVisitResult {
                    checkpoint()
                    if (--remaining >= 0) return FileVisitResult.CONTINUE
                    partial = true
                    return FileVisitResult.TERMINATE
                }

                override fun preVisitDirectory(dir: Path, attributes: BasicFileAttributes): FileVisitResult {
                    if (step() == FileVisitResult.TERMINATE) return FileVisitResult.TERMINATE
                    if (attributes.isOther || attributes.isSymbolicLink) {
                        partial = true
                        return FileVisitResult.SKIP_SUBTREE
                    }
                    return FileVisitResult.CONTINUE
                }

                override fun visitFile(file: Path, attributes: BasicFileAttributes): FileVisitResult {
                    if (step() == FileVisitResult.TERMINATE) return FileVisitResult.TERMINATE
                    if (file == root || !attributes.isRegularFile || attributes.isSymbolicLink || attributes.isOther) {
                        // Installed native libraries may be linked outside the data folder.
                        if (fixed != null || file != root.resolve("lib")) partial = true
                        return FileVisitResult.CONTINUE
                    }
                    val group = fixed ?: category(root.relativize(file))
                    sizes[group] = (sizes[group] ?: 0L) + attributes.size()
                    return FileVisitResult.CONTINUE
                }

                override fun visitFileFailed(file: Path, exc: IOException): FileVisitResult {
                    partial = true
                    return step()
                }

                override fun postVisitDirectory(dir: Path, exc: IOException?): FileVisitResult {
                    if (exc != null) partial = true
                    return FileVisitResult.CONTINUE
                }
            }
            Files.walkFileTree(root, emptySet(), 64, visitor)
        } catch (_: IOException) {
            partial = true
        } catch (_: SecurityException) {
            partial = true
        }
    }

    visit(data)
    if (externalFiles != null) {
        visit(File(externalFiles, "history"), StorageGroup.LIBRARY)
        visit(File(externalFiles, DIAGNOSTICS), StorageGroup.DIAGNOSTICS)
    }
    return StorageUsage(sizes.toList().sortedByDescending { it.second }, partial)
}
