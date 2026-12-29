package dev.screengoated.toolbox.mobile.translationgummy

import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyTranscriptRole.INPUT
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyTranscriptRole.OUTPUT
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyTranscriptRole.SEPARATOR

internal const val DEFAULT_TRANSCRIPT_LIMIT = 50
internal const val MIN_TRANSCRIPT_LIMIT = 20
internal const val MAX_TRANSCRIPT_LIMIT = 200

internal fun transcriptLimit(stored: Int?, existingRows: Int): Int =
    stored?.coerceIn(MIN_TRANSCRIPT_LIMIT, MAX_TRANSCRIPT_LIMIT)
        ?: if (existingRows > DEFAULT_TRANSCRIPT_LIMIT) MAX_TRANSCRIPT_LIMIT else DEFAULT_TRANSCRIPT_LIMIT

private fun List<TranslationGummyTranscriptItem>.splitsPair(at: Int) =
    getOrNull(at - 1)?.role == INPUT && getOrNull(at)?.role == OUTPUT

private fun List<TranslationGummyTranscriptItem>.collapseSeparators() = buildList<TranslationGummyTranscriptItem> {
    for (item in this@collapseSeparators) {
        if (item.role != SEPARATOR || (isNotEmpty() && last().role != SEPARATOR)) add(item)
    }
}

internal fun List<TranslationGummyTranscriptItem>.retainedRows(limit: Int): List<TranslationGummyTranscriptItem> {
    val overflow = size - limit
    if (overflow <= 0) return this
    return drop(if (splitsPair(overflow)) overflow + 1 else overflow).collapseSeparators()
}

internal fun List<TranslationGummyTranscriptItem>.withoutGroup(id: Long): List<TranslationGummyTranscriptItem> {
    val index = indexOfFirst { it.id == id }
    if (index < 0) return this
    val start = if (splitsPair(index)) index - 1 else index
    val end = if (splitsPair(index + 1)) index + 2 else index + 1
    return (take(start) + drop(end)).collapseSeparators()
}
