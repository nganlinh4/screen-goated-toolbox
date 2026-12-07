package dev.screengoated.toolbox.mobile.shared.io

import java.io.ByteArrayOutputStream
import java.io.InputStream

/**
 * Reads until end of stream or [limit] bytes, whichever comes first. Works on
 * every supported API level (`InputStream.readNBytes` needs API 33). Ask for
 * one byte more than allowed to tell an oversized stream from an exact one.
 */
internal fun InputStream.readBounded(limit: Int): ByteArray {
    val output = ByteArrayOutputStream(minOf(limit, 64 * 1024))
    val buffer = ByteArray(16 * 1024)
    while (output.size() < limit) {
        val read = read(buffer, 0, minOf(buffer.size, limit - output.size()))
        if (read < 0) break
        output.write(buffer, 0, read)
    }
    return output.toByteArray()
}
