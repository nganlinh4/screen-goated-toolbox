package dev.screengoated.toolbox.mobile.helpassistant

import dev.screengoated.toolbox.mobile.shared.io.cacheFileIdentity
import dev.screengoated.toolbox.mobile.shared.io.matchesCacheFile
import dev.screengoated.toolbox.mobile.shared.io.readCacheFile
import dev.screengoated.toolbox.mobile.shared.io.readExactBytes
import dev.screengoated.toolbox.mobile.shared.io.writeCacheFile
import java.io.File
import java.io.IOException
import java.nio.file.Path

/** One complete, atomic gzip and its verification contract, shared with Windows.
 * The embedded contract can verify a fallback. It never supplies a request URL.
 */
internal class HelpIndexCache(
    private val root: File,
    private val fileIdentity: (Path) -> String? = ::cacheFileIdentity,
) {
    private val slot = File(root, "index-v1.cache")
    private val expandedFile = File(root, "last-good.json")
    private val digestFile = File(root, "last-good.sha256")

    fun load(manifest: ByteArray, fetch: (HelpIndexDelivery) -> ByteArray): List<ChunkEntry> {
        val selected = parseDelivery(manifest)
        cached { readSlot(selected) }?.let { return it }
        val legacy = File(root, selected.asset)
        fun install(gzip: ByteArray): List<ChunkEntry> {
            val entries = verify(selected, gzip)
            // A failed write leaves the previous offline copy usable.
            cached {
                require(manifest.size in 1..MAX_MANIFEST)
                writeCacheFile(slot) { output ->
                    output.writeInt(manifest.size)
                    output.write(manifest)
                    output.write(gzip)
                }
                retireLegacy(legacy, selected)
            }
            return entries
        }
        cached {
            val bytes = readCacheFile(legacy) { input, size ->
                require(size == selected.sizeBytes.toLong())
                input.readExactBytes(selected.sizeBytes)
            }
            install(bytes)
        }?.let { return it }
        return try {
            install(fetch(selected))
        } catch (failure: Exception) {
            cached { readSlot(null) } ?: cached { lastGood() }
                ?: throw IOException("Failed to fetch help data: ${failure.message}", failure)
        }
    }

    private fun verify(delivery: HelpIndexDelivery, gzip: ByteArray): List<ChunkEntry> =
        parseDelivered(delivery, verifyAndExpand(delivery, gzip))

    private fun readSlot(expected: HelpIndexDelivery?): List<ChunkEntry> =
        readCacheFile(slot) { input, size ->
            val length = input.readInt()
            require(length in 1..MAX_MANIFEST)
            val manifest = ByteArray(length)
            input.readFully(manifest)
            val stored = parseDelivery(manifest)
            require(expected == null || expected == stored)
            require(size == 4L + length + stored.sizeBytes)
            verify(stored, input.readExactBytes(stored.sizeBytes))
        }

    private fun retireLegacy(legacy: File, selected: HelpIndexDelivery) {
        matchesCacheFile(legacy, selected.sizeBytes.toLong(), selected.sha256, fileIdentity)
        val markerHash = helpDigest(selected.expandedSha256.encodeToByteArray())
        if (matchesCacheFile(digestFile, 64, markerHash) &&
            matchesCacheFile(expandedFile, selected.expandedSizeBytes.toLong(), selected.expandedSha256, fileIdentity)
        ) {
            matchesCacheFile(digestFile, 64, markerHash, fileIdentity)
        }
    }

    private fun lastGood(): List<ChunkEntry> {
        val expected = readCacheFile(digestFile) { input, size ->
            require(size == 64L)
            input.readExactBytes(64).decodeToString()
        }
        val bytes = readCacheFile(expandedFile) { input, size ->
            require(size in 1L..SOURCE_EXPANDED_BYTES.toLong())
            input.readExactBytes(size.toInt())
        }
        require(helpDigest(bytes) == expected)
        return if (bytes.size >= SOURCE_HEADER.size &&
            bytes.copyOf(SOURCE_HEADER.size).contentEquals(SOURCE_HEADER)
        ) {
            parseHelpSourceIndex(bytes, "android", null)
        } else {
            parseHelpIndex(bytes, "android")
        }
    }

    private inline fun <T> cached(read: () -> T): T? = try {
        read()
    } catch (_: Exception) {
        null
    }

    companion object {
        const val MAX_MANIFEST = 16 * 1024
        private val SOURCE_HEADER = "{\"schemaVersion\":2,".encodeToByteArray()
    }
}
