package dev.screengoated.toolbox.mobile.creation

import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.Paths
import kotlinx.serialization.json.JsonNull

internal data class CreationHistoryReservations(
    val dispatchIds: Set<String> = emptySet(),
    val paths: Set<String> = emptySet(),
    val identities: Set<String> = emptySet(),
)

internal fun List<CreationDeliveryRecord>.historyReservations(): CreationHistoryReservations {
    val paths = mutableSetOf<String>()
    val identities = mutableSetOf<String>()
    for (record in this) {
        paths.addAll(listOfNotNull(record.intent.targetPath, record.pendingHandle, record.publishedPath))
        record.pendingIdentity?.let(identities::add)
        record.companion?.let { side ->
            paths.addAll(listOfNotNull(side.intent.targetPath, side.pendingHandle, side.publishedPath))
            side.pendingIdentity?.let(identities::add)
        }
    }
    return CreationHistoryReservations(mapTo(mutableSetOf()) { it.dispatchId }, paths, identities)
}

internal data class CreationDeletionFile(
    val path: String,
    val identity: String,
    val size: Long,
    val digest: String,
)

private fun CreationHistoryEntry.deletionFiles(): List<CreationDeletionFile> {
    // An entry from before ownership was recorded only authorizes forgetting the row.
    if (committedIdentity.isNullOrBlank() || committedSize == null || committedSha256.isNullOrBlank()) {
        require(!isRetainedSvgOriginal(this)) { "Saved original ownership is unavailable" }
        return emptyList()
    }
    val primary = CreationDeletionFile(outputPath, committedIdentity, committedSize, committedSha256)
    val companion = companionOutputPath()
    if (companion == null) {
        require(metadata["download"] == null || metadata["download"] == JsonNull) {
            "Result companion ownership is unavailable"
        }
        return listOf(primary)
    }
    require(!companionCommittedIdentity.isNullOrBlank() && companionCommittedSize != null &&
        !companionCommittedSha256.isNullOrBlank()
    ) { "Result companion ownership is unavailable" }
    return listOf(
        CreationDeletionFile(companion, companionCommittedIdentity, companionCommittedSize, companionCommittedSha256),
        primary,
    )
}

/** Resolve ownership for the whole snapshot before allowing the first mutation. */
internal fun prepareCreationHistoryDeletion(
    entries: List<CreationHistoryEntry>,
    selected: List<CreationHistoryEntry>,
    pendingIds: Set<String>,
    reservations: CreationHistoryReservations,
    identityOf: (String) -> String?,
    verify: (CreationDeletionFile) -> Unit,
): Map<String, List<CreationDeletionFile>> {
    val byId = entries.associateBy(CreationHistoryEntry::id)
    require(byId.size == entries.size) { "Saved result identity is ambiguous" }
    val paths = mutableSetOf<String>()
    val identities = mutableSetOf<String>()
    val planned = mutableMapOf<String, List<CreationDeletionFile>>()
    for (entry in selected) {
        require(byId[entry.id] == entry && entry.id !in planned) { "Saved result changed before deletion" }
        require(entry.id !in pendingIds && (entry.dispatchId == null || entry.dispatchId !in reservations.dispatchIds)) {
            "Saved result is awaiting recovery"
        }
        val members = entry.deletionFiles()
        for (member in members) {
            require(member.path !in reservations.paths && member.identity !in reservations.identities) {
                "Result is in use by a pending delivery"
            }
            require(paths.add(member.path) && identities.add(member.identity)) { "Saved results share a file" }
        }
        planned[entry.id] = members
    }
    if (paths.isEmpty()) return planned
    for (entry in entries) {
        if (!planned[entry.id].isNullOrEmpty()) continue
        for (path in listOfNotNull(entry.outputPath, entry.companionOutputPath())) {
            val identity = identityOf(path)
            require(path !in paths && (identity == null || identity !in identities)) { "Saved results share a file" }
        }
    }
    planned.values.forEach { it.forEach(verify) }
    return planned
}

/** A missing managed member may have been removed by an interrupted attempt.
 * Never interpret an unreachable content provider as proof of deletion. */
internal fun CreationFileStore.verifyHistoryDeletion(file: CreationDeletionFile): Boolean {
    if (!isUserOwnedCreationOutputPath(file.path)) {
        require(managedPathIdentity(file.path) == file.path) { "Saved result is outside managed storage" }
        val path = Paths.get(file.path)
        if (Files.notExists(path, LinkOption.NOFOLLOW_LINKS) && Files.isDirectory(path.parent)) return false
    }
    check(publishedArtifactMatches(file.path, file.identity, file.size, file.digest)) {
        "Saved result is unavailable or has changed"
    }
    return true
}
