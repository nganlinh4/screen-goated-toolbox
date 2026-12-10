package dev.screengoated.toolbox.mobile.history

private val LEGACY_KINDS = setOf("img" to "png", "audio" to "wav", "text" to "txt")

/**
 * True only for names a writer from before media proofs produced: `img_*.png`,
 * `audio_*.wav` or `text_*.txt`, where `*` is `yyyyMMdd_HHmmss_` followed by nine
 * fraction digits (Windows) or three millisecond digits with an optional `_` and
 * decimal id (Android). Current writers use a UUID (Android) or append a process id
 * and sequence (Windows), so a match is never an in-flight creation or a proved file.
 */
internal fun historyLegacyMediaName(name: String): Boolean {
    val dot = name.lastIndexOf('.')
    if (dot < 0) return false
    val stem = name.substring(0, dot)
    val underscore = stem.indexOf('_')
    if (underscore < 0 || (stem.substring(0, underscore) to name.substring(dot + 1)) !in LEGACY_KINDS) return false
    fun digits(field: String, lengths: IntRange) = field.length in lengths && field.all { it in '0'..'9' }
    val fields = stem.substring(underscore + 1).split('_')
    return when (fields.size) {
        3 -> digits(fields[0], 8..8) && digits(fields[1], 6..6) &&
            (digits(fields[2], 9..9) || digits(fields[2], 3..3))
        4 -> digits(fields[0], 8..8) && digits(fields[1], 6..6) && digits(fields[2], 3..3) &&
            digits(fields[3], 1..19)
        else -> false
    }
}

/** Shared storage may fold case, so any ASCII spelling of a committed name keeps its file. */
internal fun historyMediaReferenced(items: List<HistoryItem>, name: String): Boolean =
    items.any { item -> item.mediaPath.length == name.length && item.mediaPath.indices.all {
        item.mediaPath[it].asciiLowercase() == name[it].asciiLowercase()
    } }

private fun Char.asciiLowercase(): Char = if (this in 'A'..'Z') this + ('a' - 'A') else this
