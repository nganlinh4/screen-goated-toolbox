package dev.screengoated.toolbox.mobile.service.overlay

/** Expand only slots in the original source. Callers escape values for their own markup context. */
internal fun fillOverlayTemplate(source: String, values: Map<String, String>): String {
    var opening = source.indexOf("{{")
    if (opening < 0) return source
    val result = StringBuilder(source.length + values.values.sumOf { it.length })
    var copied = 0
    while (opening >= 0) {
        val end = source.indexOf("}}", opening + 2)
        if (end < 0) break
        // An adjacent CSS or JavaScript brace can precede the token.
        val start = source.lastIndexOf("{{", end - 2)
        val replacement = values[source.substring(start + 2, end)]
        if (replacement != null) {
            result.append(source, copied, start).append(replacement)
            copied = end + 2
        }
        opening = source.indexOf("{{", end + 2)
    }
    return result.append(source, copied, source.length).toString()
}
