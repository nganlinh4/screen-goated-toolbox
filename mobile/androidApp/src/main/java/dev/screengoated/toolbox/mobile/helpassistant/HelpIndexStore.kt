package dev.screengoated.toolbox.mobile.helpassistant

import android.content.Context
import dev.screengoated.toolbox.mobile.BuildConfig
import dev.screengoated.toolbox.mobile.componentupdate.ReleaseAssetUrl
import dev.screengoated.toolbox.mobile.shared.io.readBounded
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.zip.GZIPInputStream

internal class HelpIndexStore(
    private val context: Context,
    private val httpClient: OkHttpClient,
) {
    fun load(): List<ChunkEntry> {
        val delivery = parseDelivery(context.assets.open(DELIVERY_ASSET).use { it.readBytes() })
        return runCatching { loadSelected(delivery) }.getOrElse { selectedError ->
            runCatching { loadLastGood() }
                .getOrElse { cachedError ->
                    throw IOException(
                        "Failed to fetch help data: ${selectedError.message}; " +
                            "cached copy: ${cachedError.message}",
                        selectedError,
                    )
                }
        }
    }

    private fun loadSelected(delivery: HelpIndexDelivery): List<ChunkEntry> {
        val selected = File(cacheRoot(), delivery.asset)
        if (selected.isFile && selected.length() == delivery.sizeBytes.toLong()) {
            runCatching { return verifyAndParse(delivery, selected.readBytes()) }
        }
        val request = Request.Builder()
            .url(delivery.downloadUrl)
            .header("User-Agent", "ScreenGoatedToolbox-HelpData")
            .build()
        val compressed = httpClient.newCall(request).execute().use { response ->
            if (!response.isSuccessful) throw IOException("HTTP ${response.code}")
            response.body.byteStream().use { input ->
                val bytes = input.readBounded(delivery.sizeBytes + 1)
                if (bytes.size != delivery.sizeBytes) throw IOException("Invalid response length")
                bytes
            }
        }
        val expanded = verifyAndExpand(delivery, compressed)
        val entries = parseDelivered(delivery, expanded)
        cacheRoot().mkdirs()
        atomicWrite(selected, compressed)
        atomicWrite(lastGoodFile(), expanded)
        atomicWrite(lastGoodDigestFile(), delivery.expandedSha256.encodeToByteArray())
        return entries
    }

    private fun verifyAndParse(
        delivery: HelpIndexDelivery,
        compressed: ByteArray,
    ): List<ChunkEntry> = parseDelivered(delivery, verifyAndExpand(delivery, compressed))

    private fun cacheRoot(): File = File(context.filesDir, "help-assistant")

    private fun lastGoodFile(): File = File(cacheRoot(), "last-good.json")

    private fun lastGoodDigestFile(): File = File(cacheRoot(), "last-good.sha256")

    private fun loadLastGood(): List<ChunkEntry> {
        val data = lastGoodFile()
        require(data.isFile && data.length() in 1L..SOURCE_EXPANDED_BYTES.toLong())
        val bytes = data.readBytes()
        val expected = lastGoodDigestFile().readText()
        require(expected.isSha256() && sha256(bytes) == expected) { "Invalid cached help data identity" }
        return if (bytes.size >= SOURCE_HEADER.size &&
            bytes.copyOf(SOURCE_HEADER.size).contentEquals(SOURCE_HEADER)
        ) {
            parseHelpSourceIndex(bytes, "android", null)
        } else {
            parseHelpIndex(bytes, "android")
        }
    }
}

internal fun verifyAndExpand(delivery: HelpIndexDelivery, compressed: ByteArray): ByteArray {
    require(compressed.size == delivery.sizeBytes && sha256(compressed) == delivery.sha256) {
        "Invalid compressed help data identity"
    }
    return expand(delivery, compressed)
}

internal fun parseDelivered(delivery: HelpIndexDelivery, expanded: ByteArray): List<ChunkEntry> =
    if (delivery.sourceIndex) parseHelpSourceIndex(expanded, "android", delivery.entryCount)
    else parseHelpIndex(expanded, "android", delivery.entryCount)

internal data class HelpIndexDelivery(
    val version: String,
    val asset: String,
    val downloadUrl: String,
    val sizeBytes: Int,
    val sha256: String,
    val expandedSizeBytes: Int,
    val expandedSha256: String,
    val entryCount: Int,
    val sourceIndex: Boolean,
)

internal fun parseDelivery(bytes: ByteArray): HelpIndexDelivery {
    val root = JSONObject(bytes.toString(Charsets.UTF_8))
    val schema = root.getInt("schemaVersion")
    require(schema == 1 || schema == 2)
    val version = root.getString("version")
    val value = root.getJSONObject("helpIndex")
    val delivery = HelpIndexDelivery(
        version = version,
        asset = value.getString("asset"),
        downloadUrl = value.getString("downloadUrl"),
        sizeBytes = value.getInt("sizeBytes"),
        sha256 = value.getString("sha256"),
        expandedSizeBytes = value.getInt("expandedSizeBytes"),
        expandedSha256 = value.getString("expandedSha256"),
        entryCount = value.getInt("entryCount"),
        sourceIndex = schema == 2,
    )
    val expectedFormat = if (delivery.sourceIndex) "jsonl-gzip" else "json-gzip"
    require(value.getString("id") == "help-index" && value.getString("format") == expectedFormat)
    require(delivery.sha256.isSha256() && delivery.expandedSha256.isSha256())
    require(delivery.asset == "help-index-v$version-${delivery.sha256.take(16)}.json.gz")
    require(
        ReleaseAssetUrl.matches(delivery.downloadUrl, ReleaseAssetUrl.PRODUCTION_TAG, delivery.asset) ||
            BuildConfig.DEBUG &&
            ReleaseAssetUrl.matches(delivery.downloadUrl, ReleaseAssetUrl.STAGING_TAG, delivery.asset),
    )
    val maxCompressed = if (delivery.sourceIndex) SOURCE_COMPRESSED_BYTES else MAXIMUM_BYTES
    val maxExpanded = if (delivery.sourceIndex) SOURCE_EXPANDED_BYTES else MAXIMUM_BYTES
    val maxEntries = if (delivery.sourceIndex) SOURCE_MAXIMUM_ENTRIES else MAXIMUM_ENTRIES
    require(delivery.sizeBytes in 1..maxCompressed)
    require(delivery.expandedSizeBytes in 1..maxExpanded)
    require(delivery.entryCount in 1..maxEntries)
    return delivery
}

internal fun parseHelpIndex(
    bytes: ByteArray,
    platform: String,
    expectedEntries: Int? = null,
): List<ChunkEntry> {
    require(bytes.size <= MAXIMUM_BYTES)
    val root = JSONObject(bytes.toString(Charsets.UTF_8))
    require(root.getInt("schemaVersion") == 1)
    val raw = root.getJSONArray("entries")
    require(raw.length() in 1..MAXIMUM_ENTRIES)
    require(expectedEntries == null || raw.length() == expectedEntries)
    return buildList {
        for (index in 0 until raw.length()) {
            val value = raw.getJSONObject(index)
            val path = value.getString("path")
            val text = value.getString("text")
            val platforms = value.getJSONArray("platforms")
            require(path.isNotEmpty() && path.length <= 256)
            require(text.isNotEmpty() && text.length <= MAXIMUM_DOCUMENT_CHARS)
            val supported = (0 until platforms.length()).map(platforms::getString)
            require(supported.isNotEmpty() && supported.all { it == "windows" || it == "android" })
            if (platform in supported) add(ChunkEntry(path, text))
        }
    }
}

private fun expand(delivery: HelpIndexDelivery, compressed: ByteArray): ByteArray {
    val output = ByteArrayOutputStream(delivery.expandedSizeBytes)
    GZIPInputStream(ByteArrayInputStream(compressed)).use { input ->
        val buffer = ByteArray(8192)
        while (true) {
            val count = input.read(buffer)
            if (count < 0) break
            output.write(buffer, 0, count)
            require(output.size() <= delivery.expandedSizeBytes) { "Expanded help data is too large" }
        }
    }
    return output.toByteArray().also { expanded ->
        require(
            expanded.size == delivery.expandedSizeBytes &&
                sha256(expanded) == delivery.expandedSha256,
        ) { "Invalid expanded help data identity" }
    }
}

private fun atomicWrite(target: File, bytes: ByteArray) {
    target.parentFile?.mkdirs()
    val temporary = Files.createTempFile(requireNotNull(target.parentFile).toPath(), target.name, ".partial")
    try {
        Files.write(temporary, bytes)
        Files.move(temporary, target.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
    } finally {
        Files.deleteIfExists(temporary)
    }
}

private fun sha256(bytes: ByteArray): String =
    MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

private fun String.isSha256(): Boolean =
    length == 64 && all { it.isDigit() || it in 'a'..'f' }

private const val DELIVERY_ASSET = "help-assistant/delivery.json"
private const val MAXIMUM_BYTES = 4 * 1024 * 1024
private const val MAXIMUM_ENTRIES = 128
private const val MAXIMUM_DOCUMENT_CHARS = 128 * 1024
private const val SOURCE_COMPRESSED_BYTES = 64 * 1024 * 1024
private const val SOURCE_EXPANDED_BYTES = 128 * 1024 * 1024
internal const val SOURCE_MAXIMUM_ENTRIES = 131_072
private val SOURCE_HEADER = "{\"schemaVersion\":2,".encodeToByteArray()
