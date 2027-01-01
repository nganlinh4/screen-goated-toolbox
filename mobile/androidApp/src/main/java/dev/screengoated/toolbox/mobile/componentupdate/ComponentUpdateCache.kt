package dev.screengoated.toolbox.mobile.componentupdate

import android.content.Context
import dev.screengoated.toolbox.mobile.BuildConfig
import java.io.File
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.StandardCopyOption

internal object ComponentUpdateCache {
    fun loadHighest(context: Context): VerifiedComponentCatalog? {
        val root = root(context)
        if (!root.exists()) return null
        requireRegularDirectory(root)
        val candidates = root.listFiles().orEmpty()
            .filter { CACHED_CATALOG.matches(it.name) }
            .take(MAXIMUM_CACHED_CATALOGS + 1)
        require(candidates.size <= MAXIMUM_CACHED_CATALOGS)
        // Names embed the zero-padded sequence that was verified when they were stored.
        return candidates.sortedByDescending(File::getName).firstNotNullOfOrNull { catalogFile ->
            runCatching {
                val catalog = readRegular(catalogFile, MAXIMUM_CATALOG_BYTES.toLong())
                val signature = readRegular(
                    File(root, catalogFile.name.removeSuffix(".json") + ".sig"),
                    64L,
                )
                verifyComponentCatalog(context, catalog, signature, BuildConfig.VERSION_NAME)
            }.getOrNull()
        }
    }

    /** Whether a completed check is recent enough that this launch need not repeat it. */
    fun checkedRecently(context: Context): Boolean =
        isRecentCheck(checkMarker(context).lastModified(), System.currentTimeMillis())

    fun markChecked(context: Context) {
        val marker = checkMarker(context)
        marker.parentFile?.mkdirs()
        marker.writeBytes(byteArrayOf())
        marker.setLastModified(System.currentTimeMillis())
    }

    @Synchronized
    fun store(context: Context, name: String, catalog: ByteArray, signature: ByteArray) {
        require(CACHED_CATALOG.matches(name))
        val root = root(context).apply { mkdirs() }
        requireRegularDirectory(root)
        storeOne(root, name, catalog)
        storeOne(root, name.removeSuffix(".json") + ".sig", signature)
        prune(root, keep = name)
    }

    /** Signature first, so a crash mid-prune never leaves an unsigned catalog that looks current. */
    private fun prune(root: File, keep: String) {
        val names = root.listFiles().orEmpty().map(File::getName).filter { CACHED_CATALOG.matches(it) }
        cachedCatalogsToPrune(names, keep).forEach { stale ->
            File(root, stale.removeSuffix(".json") + ".sig").delete()
            File(root, stale).delete()
        }
    }

    private fun storeOne(root: File, name: String, bytes: ByteArray) {
        val target = File(root, name)
        if (target.exists()) {
            require(readRegular(target, bytes.size.toLong()).contentEquals(bytes)) {
                "Existing component catalog cache entry has different bytes"
            }
            return
        }
        val temporary = File(root, "$name.${android.os.Process.myPid()}.download")
        if (temporary.exists()) {
            require(
                Files.isRegularFile(temporary.toPath(), LinkOption.NOFOLLOW_LINKS) &&
                    !Files.isSymbolicLink(temporary.toPath()),
            ) { "Component catalog staging path is unsafe" }
            check(temporary.delete()) { "Could not clear stale component catalog staging file" }
        }
        check(temporary.createNewFile()) { "Component catalog staging file already exists" }
        try {
            temporary.outputStream().use { output ->
                output.write(bytes)
                output.flush()
                output.fd.sync()
            }
            Files.move(temporary.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE)
        } finally {
            temporary.delete()
        }
    }

    private fun root(context: Context) = File(context.noBackupFilesDir, "component-update-catalog")

    private fun checkMarker(context: Context) = File(root(context), "last-check")
}

/** A missing marker reads as time 0, and one from the future means the clock was changed. */
internal fun isRecentCheck(checkedAt: Long, now: Long): Boolean =
    checkedAt > 0 && now - checkedAt in 0 until LAUNCH_CHECK_INTERVAL_MS

/** Keeps the just-stored catalog plus the newest few by name; names embed a zero-padded sequence. */
internal fun cachedCatalogsToPrune(
    names: List<String>,
    keep: String,
    retained: Int = RETAINED_CACHED_CATALOGS,
): List<String> {
    val newest = names.sortedDescending().take(retained).toSet()
    return names.filter { it != keep && it !in newest }
}

private fun readRegular(file: File, maximum: Long): ByteArray {
    require(file.isFile && !Files.isSymbolicLink(file.toPath()) && file.length() <= maximum)
    return file.readBytes()
}

private fun requireRegularDirectory(directory: File) {
    require(directory.isDirectory && !Files.isSymbolicLink(directory.toPath()))
}

private val CACHED_CATALOG =
    Regex("^sgt-component-catalog-v\\d{6}-[0-9a-fA-F]{16}\\.json$")
private const val MAXIMUM_CACHED_CATALOGS = 64
internal const val LAUNCH_CHECK_INTERVAL_MS = 6L * 60 * 60 * 1000
private const val RETAINED_CACHED_CATALOGS = 4
