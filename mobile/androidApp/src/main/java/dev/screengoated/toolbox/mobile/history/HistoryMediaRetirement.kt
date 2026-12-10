package dev.screengoated.toolbox.mobile.history

import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.FileFingerprint
import dev.screengoated.toolbox.mobile.phonecontrol.provider.fileio.FileTransactionIo
import java.nio.file.Path
import java.util.UUID

internal fun retireHistoryMedia(io: FileTransactionIo, directory: Path, item: HistoryItem) {
    if (historyMediaNameMatches(item.itemType, item.mediaPath)) {
        retireHistoryMediaEntry(io, directory, item.mediaPath, item.mediaProof)
    }
}

/**
 * Move the name first so only the verified object in the private slot can be deleted.
 * A proved entry is retired only while it is still the object history wrote. An entry
 * saved before media proofs is bound to the regular file this call opens without
 * following links: its observed identity and content stand in for the proof.
 */
internal fun retireHistoryMediaEntry(io: FileTransactionIo, directory: Path, name: String, proof: HistoryMediaProof?) {
    val maximum = if (proof == null) Int.MAX_VALUE else proof.size.takeIf { it in 0..Int.MAX_VALUE.toLong() }?.toInt() ?: return
    val stagingDirectory = directory.toAbsolutePath().normalize().parent?.resolve(".history-retired") ?: return
    if (stagingDirectory == directory.toAbsolutePath().normalize()) return

    mediaOperation {
        HistoryDirectoryRoute(io, directory).use { source ->
            val opened = io.file(source.parent, name) ?: return@use
            opened.use ownedFile@ { owned ->
                val identity = owned.identity
                if (proof != null && "${identity.device}:${identity.inode}" != proof.identity) return@ownedFile
                val fingerprint = owned.fingerprint(maximum)
                if (proof != null && fingerprint != FileFingerprint(proof.size, proof.sha256)) return@ownedFile
                owned.requireSingleLink()
                HistoryDirectoryRoute(io, stagingDirectory, createMissing = true).use { staging ->
                    staging.syncCreatedDirectories()
                    val slot = UUID.randomUUID().toString()
                    source.revalidate()
                    staging.revalidate()
                    io.moveNoReplace(source.parent, name, staging.parent, slot)
                    var deleted = false
                    try {
                        source.revalidate()
                        openVerifiedHistoryMedia(io, staging, slot, identity, fingerprint, maximum).use { captured ->
                            captured.requireSingleLink()
                            io.unlinkStagedFile(staging.parent, slot, captured)
                            deleted = true
                        }
                        staging.parent.sync()
                        source.parent.sync()
                    } finally {
                        if (!deleted) runCatching {
                            io.moveNoReplace(staging.parent, slot, source.parent, name)
                        }
                    }
                }
            }
        }
    }
}
