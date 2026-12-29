package dev.screengoated.toolbox.mobile.history

import kotlinx.serialization.Serializable

internal const val DEFAULT_HISTORY_LIMIT: Int = 50
internal const val MIN_HISTORY_LIMIT: Int = 10
internal const val MAX_HISTORY_LIMIT: Int = 200

@Serializable
enum class HistoryType {
    IMAGE,
    AUDIO,
    TEXT,
}

@Serializable
data class HistoryItem(
    val id: Long,
    val timestamp: String,
    val itemType: HistoryType,
    val text: String,
    val mediaPath: String,
    val mediaProof: HistoryMediaProof? = null,
)

@Serializable
data class HistoryMediaProof(val identity: String, val size: Long, val sha256: String)

enum class HistoryStorageError { LOAD_FAILED, WRITE_FAILED, STORAGE_CHANGED }

@Serializable
data class StoredHistoryDatabase(
    val version: Int = 1,
    val items: List<HistoryItem> = emptyList(),
)

@Serializable
data class HistorySettings(
    val schemaVersion: Int = 1,
    val maxItems: Int = DEFAULT_HISTORY_LIMIT,
    val hasExplicitMaxItems: Boolean = false,
    val maxCreationItems: Int? = null,
) {
    val creationLimit: Int get() = clampHistoryLimit(maxCreationItems ?: maxItems)
}

data class HistoryUiState(
    val items: List<HistoryItem> = emptyList(),
    val maxItems: Int = DEFAULT_HISTORY_LIMIT,
    val maxCreationItems: Int = DEFAULT_HISTORY_LIMIT,
    val mediaDirectoryPath: String? = null,
    val supportsFolderOpen: Boolean = false,
    val storageError: HistoryStorageError? = null,
    val storageUnavailable: Boolean = false,
    val pendingCleanups: Int = 0,
    val cleanupRevision: Long = 0,
)

internal fun clampHistoryLimit(value: Int): Int {
    return value.coerceIn(MIN_HISTORY_LIMIT, MAX_HISTORY_LIMIT)
}

internal fun normalizeHistorySettings(settings: HistorySettings): HistorySettings {
    val clamped = clampHistoryLimit(settings.maxItems)
    val normalizedMaxItems = if (!settings.hasExplicitMaxItems && clamped == MAX_HISTORY_LIMIT) {
        DEFAULT_HISTORY_LIMIT
    } else {
        clamped
    }
    return settings.copy(
        maxItems = normalizedMaxItems,
        maxCreationItems = settings.maxCreationItems?.let(::clampHistoryLimit) ?: normalizedMaxItems,
    )
}

internal fun filterHistoryItems(
    items: List<HistoryItem>,
    query: String,
): List<HistoryItem> {
    val normalized = query.trim().lowercase()
    if (normalized.isEmpty()) {
        return items
    }
    return items.filter { item ->
        item.text.lowercase().contains(normalized) || item.timestamp.lowercase().contains(normalized)
    }
}
