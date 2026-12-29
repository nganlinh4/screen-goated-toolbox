package dev.screengoated.toolbox.mobile.history

import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.FileObjectId
import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.FileTransactionIo
import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.TransactionDirectory
import dev.screengoated.toolbox.mobile.shared.io.storageWalkRoot
import java.io.IOException
import java.nio.file.Path

internal class HistoryDirectoryChanged : IOException("History directory changed")

/** Pin the app root and each descendant, then repeat the walk at each boundary. */
internal class HistoryDirectoryRoute(
    private val io: FileTransactionIo,
    path: Path,
    createMissing: Boolean = false,
    fullRoute: Boolean = false,
) : AutoCloseable {
    private val directory = path.toAbsolutePath().normalize()
    private val root = if (fullRoute) requireNotNull(directory.root) else storageWalkRoot(directory)
    private val components = directory.drop(root.nameCount).map(Path::toString)
    private val retained = mutableListOf<TransactionDirectory>()
    private val createdParents = mutableListOf<TransactionDirectory>()
    val parent: TransactionDirectory get() = retained.last()
    val identities get() = retained.map { it.identity }

    init {
        try {
            retained += io.directory(root.toString())
            for (name in components) {
                val child = io.directory(parent, name) ?: run {
                    if (!createMissing) throw IOException("History directory unavailable")
                    if (io.makeDirectory(parent, name)) createdParents += parent
                    io.directory(parent, name) ?: throw IOException("History directory unavailable")
                }
                retained += child
            }
            revalidate()
        } catch (error: Throwable) {
            close()
            throw error
        }
    }

    fun syncCreatedDirectories() { createdParents.asReversed().forEach { it.sync() } }

    fun matchesReceipt(stored: List<FileObjectId>): Boolean =
        historyAncestorsMatch(stored, identities, directory.nameCount + 1) {
            HistoryDirectoryRoute(io, directory, fullRoute = true).use { it.identities }
        }

    fun revalidate() {
        var current = io.directory(root.toString())
        try {
            if (current.identity != retained.first().identity) throw HistoryDirectoryChanged()
            for ((index, name) in components.withIndex()) {
                val child = io.directory(current, name) ?: throw HistoryDirectoryChanged()
                val previous = current
                current = child
                previous.close()
                if (current.identity != retained[index + 1].identity) throw HistoryDirectoryChanged()
            }
        } finally {
            current.close()
        }
    }

    override fun close() { retained.asReversed().forEach { runCatching { it.close() } } }
}

/** Older receipts pinned the route from the filesystem root. Verify the entire
 * old route as well as the retained private chain before accepting one. */
internal fun historyAncestorsMatch(
    stored: List<FileObjectId>,
    current: List<FileObjectId>,
    fullDepth: Int,
    readFullRoute: () -> List<FileObjectId>,
): Boolean {
    if (stored == current) return true
    return stored.size == fullDepth && fullDepth > current.size &&
        stored.takeLast(current.size) == current && readFullRoute() == stored
}
