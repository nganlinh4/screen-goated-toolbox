package dev.screengoated.toolbox.mobile.service.tts

/** The translate_tts endpoint rejects `q` values longer than about 200 characters. */
internal const val GOOGLE_TTS_MAX_CHARS = 200

private val SENTENCE_ENDS = intArrayOf('.'.code, '!'.code, '?'.code, '。'.code, '！'.code, '？'.code, '\n'.code)

/**
 * Port of Windows `split_google_tts_text` (src/api/tts/worker/worker_google.rs):
 * pieces of at most [maxChars] code points, preferring sentence ends, then
 * whitespace, and hard-splitting only unbroken runs. Cases are shared in
 * parity-fixtures/tts-runtime/google-split.json.
 */
internal fun splitGoogleTtsText(text: String, maxChars: Int = GOOGLE_TTS_MAX_CHARS): List<String> {
    val limit = maxChars.coerceAtLeast(1)
    val codePoints = text.codePoints().toArray()
    val pieces = mutableListOf<String>()
    var start = skipWhitespace(codePoints, 0)
    val end = trimEnd(codePoints, start, codePoints.size)
    while (start < end) {
        if (end - start <= limit) {
            pieces += String(codePoints, start, end - start)
            break
        }
        val windowEnd = start + limit
        var splitAt = windowEnd
        val sentenceEnd = (windowEnd - 1 downTo start).firstOrNull { codePoints[it] in SENTENCE_ENDS }
        if (sentenceEnd != null) {
            splitAt = sentenceEnd + 1
        } else {
            val space = (windowEnd - 1 downTo start + 1).firstOrNull { isUnicodeWhiteSpace(codePoints[it]) }
            if (space != null) splitAt = space
        }
        val pieceStart = skipWhitespace(codePoints, start, splitAt)
        val pieceEnd = trimEnd(codePoints, pieceStart, splitAt)
        if (pieceStart < pieceEnd) pieces += String(codePoints, pieceStart, pieceEnd - pieceStart)
        start = skipWhitespace(codePoints, splitAt, end)
    }
    return pieces
}

private fun skipWhitespace(codePoints: IntArray, from: Int, until: Int = codePoints.size): Int {
    var index = from
    while (index < until && isUnicodeWhiteSpace(codePoints[index])) index++
    return index
}

private fun trimEnd(codePoints: IntArray, from: Int, until: Int): Int {
    var index = until
    while (index > from && isUnicodeWhiteSpace(codePoints[index - 1])) index--
    return index
}

/** Unicode `White_Space`, which Rust's `char::is_whitespace` and `str::trim` use. */
private fun isUnicodeWhiteSpace(codePoint: Int): Boolean = when (codePoint) {
    in 0x09..0x0D, 0x20, 0x85, 0xA0, 0x1680, in 0x2000..0x200A,
    0x2028, 0x2029, 0x202F, 0x205F, 0x3000 -> true
    else -> false
}
