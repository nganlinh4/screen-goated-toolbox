package dev.screengoated.toolbox.mobile.ui.i18n

import dev.screengoated.toolbox.mobile.storage.StorageGroup

data class MobileStorageLocale(
    val title: String,
    val button: String,
    val measuring: String,
    val scope: String,
    val partial: String,
    val refresh: String,
    val limits: String,
    val limitNote: String,
    val creationLimit: String,
    val transcriptHint: String,
    val manageTools: String,
    val library: String,
    val creations: String,
    val tools: String,
    val browser: String,
    val cache: String,
    val diagnostics: String,
    val other: String,
) {
    internal fun label(group: StorageGroup): String = when (group) {
        StorageGroup.LIBRARY -> library
        StorageGroup.CREATION -> creations
        StorageGroup.TOOLS -> tools
        StorageGroup.BROWSER -> browser
        StorageGroup.CACHE -> cache
        StorageGroup.DIAGNOSTICS -> diagnostics
        StorageGroup.OTHER -> other
    }
}
