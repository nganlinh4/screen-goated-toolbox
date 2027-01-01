package dev.screengoated.toolbox.mobile.uiassets

import android.content.Context
import dev.screengoated.toolbox.mobile.BuildConfig
import dev.screengoated.toolbox.mobile.componentupdate.ReleaseAssetUrl
import dev.screengoated.toolbox.mobile.shared.io.matchesCacheFile
import dev.screengoated.toolbox.mobile.shared.io.readExactBytes
import dev.screengoated.toolbox.mobile.shared.io.regularCachePath
import dev.screengoated.toolbox.mobile.shared.io.writeCacheFile
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.zip.ZipInputStream
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject

internal data class UiAssetFileSpec(
    val path: String,
    val sizeBytes: Long,
    val sha256: String,
)

internal data class UiAssetPackContract(
    val id: String,
    val asset: String,
    val downloadUrl: String,
    val sizeBytes: Long,
    val sha256: String,
    val unpackedSizeBytes: Long,
    val files: List<UiAssetFileSpec>,
)

internal object VerifiedAssetPackStore {
    private const val MAX_ARCHIVE_BYTES = 32L * 1024L * 1024L
    private const val MAX_FILES = 64

    private val verified = ConcurrentHashMap<File, UiAssetPackContract>()
    private val locks = ConcurrentHashMap<File, Any>()

    fun parsePackContract(
        manifestBytes: ByteArray,
        sectionKey: String,
        expectedId: String,
        assetPrefix: String,
    ): UiAssetPackContract {
        val root = JSONObject(manifestBytes.toString(Charsets.UTF_8))
        require(root.getInt("schemaVersion") == 1) { "Unsupported UI asset delivery schema" }
        val node = root.getJSONObject(sectionKey)
        val id = node.getString("id")
        val asset = node.getString("asset")
        val downloadUrl = node.getString("downloadUrl")
        val sizeBytes = node.getLong("sizeBytes")
        val sha256 = node.getString("sha256").lowercase()
        val unpackedSizeBytes = node.getLong("unpackedSizeBytes")
        val filesJson = node.getJSONArray("files")

        require(id == expectedId && id.matches(Regex("[a-z0-9][a-z0-9-]{0,95}"))) {
            "Unexpected UI asset contract id: $id"
        }
        require(sha256.isSha256()) { "Invalid archive digest for $id" }
        require(asset == "$assetPrefix-${sha256.take(16)}.zip") {
            "UI asset archive is not content-addressed: $asset"
        }
        require(
            ReleaseAssetUrl.matches(downloadUrl, ReleaseAssetUrl.PRODUCTION_TAG, asset) ||
                (BuildConfig.DEBUG &&
                    ReleaseAssetUrl.matches(downloadUrl, ReleaseAssetUrl.STAGING_TAG, asset)),
        ) { "UI asset URL is outside the verified release channel" }
        require(sizeBytes in 1L..MAX_ARCHIVE_BYTES && unpackedSizeBytes in 1L..MAX_ARCHIVE_BYTES) {
            "UI asset sizes out of bounds"
        }
        require(filesJson.length() in 1..MAX_FILES) { "UI asset file count out of bounds" }

        val files = ArrayList<UiAssetFileSpec>(filesJson.length())
        val seen = HashSet<String>(filesJson.length())
        var unpackedTotal = 0L
        for (i in 0 until filesJson.length()) {
            val item = filesJson.getJSONObject(i)
            val path = item.getString("path")
            val fileSize = item.getLong("sizeBytes")
            val fileSha = item.getString("sha256").lowercase()
            require(isSafeRelativePath(path) && seen.add(path)) { "Invalid UI asset path: $path" }
            require(fileSize in 1L..(unpackedSizeBytes - unpackedTotal) && fileSha.isSha256()) {
                "Invalid UI asset file spec: $path"
            }
            unpackedTotal += fileSize
            files.add(UiAssetFileSpec(path = path, sizeBytes = fileSize, sha256 = fileSha))
        }
        require(unpackedTotal == unpackedSizeBytes) { "UI asset unpacked size mismatch" }
        return UiAssetPackContract(
            id = id,
            asset = asset,
            downloadUrl = downloadUrl,
            sizeBytes = sizeBytes,
            sha256 = sha256,
            unpackedSizeBytes = unpackedSizeBytes,
            files = files,
        )
    }

    private fun packRoot(context: Context) = File(context.applicationContext.filesDir, "ui-assets")

    private fun retention(context: Context) =
        UiAssetRetention(File(context.applicationContext.noBackupFilesDir, "ui-assets"))

    fun removePack(context: Context, id: String) = retention(context).removePack(File(packRoot(context), id))

    fun ensureInstalled(
        context: Context,
        httpClient: OkHttpClient,
        contract: UiAssetPackContract,
    ): File {
        return install(packRoot(context), contract, retention(context)) {
            val request = Request.Builder()
                .url(contract.downloadUrl)
                .header("User-Agent", "ScreenGoatedToolbox-UIAssets")
                .build()
            httpClient.newCall(request).execute().use { response ->
                if (!response.isSuccessful) {
                    throw IOException("HTTP ${response.code} downloading ${contract.asset}")
                }
                response.body.byteStream().use { it.readExactBytes(contract.sizeBytes.toInt()) }
            }
        }
    }

    internal fun install(
        root: File,
        contract: UiAssetPackContract,
        retention: UiAssetRetention,
        fetch: () -> ByteArray,
    ): File {
        val parent = File(root, contract.id)
        val dir = File(parent, contract.sha256.take(16))
        // All versions of a pack share one installer and one in-memory entry.
        synchronized(locks.computeIfAbsent(parent) { Any() }) {
            require(regularCachePath(dir))
            if (verified[parent] == contract && dir.isDirectory) return dir
            if (!verifyDirectory(dir, contract)) {
                val extracted = verifyAndExtractZip(fetch(), contract)
                for (spec in contract.files) {
                    val target = resolveSafeFile(dir, spec.path)
                        ?: throw IOException("Unsafe target path ${spec.path}")
                    writeCacheFile(target) { it.write(extracted.getValue(spec.path)) }
                }
                if (!verifyDirectory(dir, contract)) {
                    throw IOException("Installed UI asset pack ${contract.id} failed post-write verification")
                }
            }
            retention.recordVerified(dir, contract)
            verified[parent] = contract
            return dir
        }
    }

    internal fun verifyAndExtractZip(
        archiveBytes: ByteArray,
        contract: UiAssetPackContract,
    ): Map<String, ByteArray> {
        if (archiveBytes.size.toLong() != contract.sizeBytes || sha256Hex(archiveBytes) != contract.sha256) {
            throw IOException("${contract.asset} failed archive checksum verification")
        }
        val expectedByPath = contract.files.associateBy { it.path }
        val extracted = LinkedHashMap<String, ByteArray>(contract.files.size)
        var total = 0L
        ZipInputStream(ByteArrayInputStream(archiveBytes)).use { zis ->
            while (true) {
                val entry = zis.nextEntry ?: break
                if (entry.isDirectory) {
                    throw IOException("UI asset archive contains directory entry ${entry.name}")
                }
                val name = entry.name
                val spec = expectedByPath[name]
                    ?: throw IOException("Undeclared UI asset archive entry $name")
                if (name in extracted) {
                    throw IOException("Duplicate UI asset archive entry $name")
                }
                val bytes = zis.readExactBytes(spec.sizeBytes.toInt())
                if (bytes.size.toLong() != spec.sizeBytes || sha256Hex(bytes) != spec.sha256) {
                    throw IOException("UI asset entry $name failed checksum verification")
                }
                total += spec.sizeBytes
                if (total > contract.unpackedSizeBytes) {
                    throw IOException("UI asset archive exceeded declared unpacked size")
                }
                extracted[name] = bytes
                zis.closeEntry()
            }
        }
        if (extracted.size != contract.files.size || total != contract.unpackedSizeBytes) {
            throw IOException("UI asset archive ${contract.asset} is incomplete")
        }
        return extracted
    }

    internal fun verifyDirectory(dir: File, contract: UiAssetPackContract): Boolean {
        if (!regularCachePath(dir) || !dir.isDirectory) return false
        for (spec in contract.files) {
            val file = resolveSafeFile(dir, spec.path) ?: return false
            if (!matchesCacheFile(file, spec.sizeBytes, spec.sha256)) return false
        }
        return true
    }

    internal fun resolveSafeFile(root: File, relativePath: String): File? {
        if (!isSafeRelativePath(relativePath)) return null
        var current = root
        for (segment in relativePath.split('/')) {
            current = File(current, segment)
        }
        return current.takeIf(::regularCachePath)
    }

    private fun isSafeRelativePath(path: String): Boolean {
        if (path.isEmpty() || path.length > 512 || path.any { it in "\\:\u0000" }) return false
        return path.split('/').all { segment -> segment.isNotEmpty() && segment != "." && segment != ".." }
    }

    internal fun sha256Hex(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    private fun String.isSha256(): Boolean =
        length == 64 && all { it.isDigit() || it in 'a'..'f' }
}
