package dev.screengoated.toolbox.mobile.service.dj

import dev.screengoated.toolbox.mobile.BuildConfig
import dev.screengoated.toolbox.mobile.componentupdate.ReleaseAssetUrl
import org.json.JSONObject

/** One file of the music engine, and where its bytes begin in the published archive. */
internal data class LiveMusicFile(val path: String, val offset: Long, val sizeBytes: Long, val sha256: String)

internal const val LIVE_MUSIC_CONTRACT = "dj/android-live-music-v1.json"

/** The one music engine this app was built for. */
internal data class LiveMusicContract(
    val downloadUrl: String,
    val sha256: String,
    val files: List<LiveMusicFile>,
) {
    val version = sha256.take(16)
    val totalBytes = files.sumOf(LiveMusicFile::sizeBytes)

    companion object {
        private const val PREFIX = "sgt-live-music-android-arm64"
        private val SHA256 = Regex("[0-9a-f]{64}")
        private val PATH = Regex("[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*")

        fun parse(json: String): LiveMusicContract {
            val root = JSONObject(json)
            require(root.getInt("schemaVersion") == 1 && root.getString("id") == "android-live-music")
            val sha256 = root.getString("sha256")
            val asset = root.getString("asset")
            val url = root.getString("downloadUrl")
            val archiveBytes = root.getLong("sizeBytes")
            require(SHA256.matches(sha256) && asset == "$PREFIX-${sha256.take(16)}.zip") { "Unexpected archive" }
            require(
                ReleaseAssetUrl.matches(url, ReleaseAssetUrl.PRODUCTION_TAG, asset) ||
                    (BuildConfig.DEBUG && ReleaseAssetUrl.matches(url, ReleaseAssetUrl.STAGING_TAG, asset)),
            ) { "The archive is outside the release channel" }
            val listed = root.getJSONArray("files")
            val files = List(listed.length()) { index ->
                val file = listed.getJSONObject(index)
                LiveMusicFile(file.getString("path"), file.getLong("offset"), file.getLong("sizeBytes"), file.getString("sha256"))
            }
            require(files.isNotEmpty() && files.distinctBy(LiveMusicFile::path).size == files.size)
            var end = 0L
            for (file in files) {
                require(PATH.matches(file.path) && file.path.split('/').none { it == "." || it == ".." }) { "Bad path" }
                require(SHA256.matches(file.sha256) && file.sizeBytes > 0) { "Bad file" }
                require(file.offset >= end && file.sizeBytes <= archiveBytes - file.offset) { "Bad place" }
                end = file.offset + file.sizeBytes
            }
            return LiveMusicContract(url, sha256, files)
        }
    }
}
