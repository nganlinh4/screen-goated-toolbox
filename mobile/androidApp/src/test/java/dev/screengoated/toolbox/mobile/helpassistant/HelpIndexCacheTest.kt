package dev.screengoated.toolbox.mobile.helpassistant

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.zip.GZIPOutputStream
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class HelpIndexCacheTest {
    @get:Rule val folder = TemporaryFolder()

    private data class Pack(val manifest: ByteArray, val gzip: ByteArray, val source: ByteArray)

    private fun pack(text: String): Pack {
        val source = """{"schemaVersion":1,"entries":[{"path":"help","text":"$text","platforms":["windows","android"]}]}"""
            .encodeToByteArray()
        val stream = ByteArrayOutputStream()
        GZIPOutputStream(stream).use { it.write(source) }
        val gzip = stream.toByteArray()
        val hash = helpDigest(gzip)
        val asset = "help-index-v1-${hash.take(16)}.json.gz"
        val contract = JSONObject()
            .put("id", "help-index")
            .put("asset", asset)
            .put("format", "json-gzip")
            .put("sha256", hash)
            .put("sizeBytes", gzip.size)
            .put("expandedSha256", helpDigest(source))
            .put("expandedSizeBytes", source.size)
            .put("entryCount", 1)
            .put("downloadUrl", "https://github.com/nganlinh4/screen-goated-toolbox/releases/download/sgt-runtime-bundles/$asset")
        val manifest = JSONObject().put("schemaVersion", 1).put("version", "1")
            .put("helpIndex", contract).toString().encodeToByteArray()
        return Pack(manifest, gzip, source)
    }

    @Test
    fun updatesReplaceOneCompressedCopyAndKeepLastVerifiedDataIfDownloadFails() {
        val root = folder.newFolder()
        val cache = HelpIndexCache(root)
        for (text in listOf("first", "second", "third")) {
            val data = pack(text)
            assertEquals(text, cache.load(data.manifest) { data.gzip }.single().text)
            assertEquals(text, cache.load(data.manifest) { throw AssertionError("cache miss") }.single().text)
            val slot = requireNotNull(root.listFiles()).single()
            assertEquals(4L + data.manifest.size + data.gzip.size, slot.length())
        }
        val slot = requireNotNull(root.listFiles()).single()
        val before = slot.readBytes()
        val replacement = pack("replacement")
        assertEquals("third", cache.load(replacement.manifest) { throw IOException("offline") }.single().text)
        assertEquals("third", cache.load(replacement.manifest) { byteArrayOf(1) }.single().text)
        assertArrayEquals(before, slot.readBytes())
        for (invalid in listOf(ByteArray(4) { -1 }, before + 0.toByte(), before.copyOf(before.size - 1))) {
            slot.writeBytes(invalid)
            assertThrows(IOException::class.java) {
                cache.load(replacement.manifest) { throw IOException("offline") }
            }
        }
    }

    @Test
    fun legacyUpgradeRequiresVerifiedBytesAndSuccessfulPublication() {
        for (changed in listOf(false, true)) {
            val root = folder.newFolder()
            val cache = HelpIndexCache(root) { it.toString() }
            val data = pack("old")
            val legacy = File(root, parseDelivery(data.manifest).asset).apply { writeBytes(data.gzip) }
            val marker = File(root, "last-good.sha256").apply { writeText(helpDigest(data.source)) }
            val json = File(root, "last-good.json").apply {
                writeBytes(if (changed) ByteArray(data.source.size) else data.source)
            }
            val other = File(root, "help-index-v1-other.json.gz").apply { writeText("untouched") }
            val slot = File(root, "index-v1.cache")
            assertTrue(slot.mkdir())
            assertEquals("old", cache.load(data.manifest) { throw AssertionError() }.single().text)
            assertTrue(legacy.exists() && marker.exists() && json.exists())
            assertTrue(slot.delete())
            assertEquals("old", cache.load(data.manifest) { throw AssertionError() }.single().text)
            assertFalse(legacy.exists())
            assertEquals(changed, json.exists())
            assertEquals(changed, marker.exists())
            assertEquals("untouched", other.readText())
        }
    }

    @Test
    fun unknownAndReplacedIdentitiesKeepLegacyData() {
        for (unknown in listOf(false, true)) {
            val root = folder.newFolder()
            var inode = 0
            val cache = HelpIndexCache(root) { if (unknown) null else (++inode).toString() }
            val data = pack("old")
            val legacy = File(root, parseDelivery(data.manifest).asset).apply { writeBytes(data.gzip) }
            cache.load(data.manifest) { throw AssertionError() }
            assertArrayEquals(data.gzip, legacy.readBytes())
        }
    }

    @Test
    fun legacyFallbackRequiresDigestAndExpansionRequiresExactLength() {
        val root = folder.newFolder()
        val cache = HelpIndexCache(root)
        val data = pack("previous")
        val fresh = pack("new").manifest
        val selected = parseDelivery(data.manifest)
        for (delta in listOf(-1, 1)) {
            val wrong = selected.copy(expandedSizeBytes = selected.expandedSizeBytes + delta)
            assertThrows(IOException::class.java) { verifyAndExpand(wrong, data.gzip) }
        }
        File(root, "last-good.json").writeBytes(data.source)
        val marker = File(root, "last-good.sha256")
        marker.writeText(helpDigest(data.source))
        assertEquals("previous", cache.load(fresh) { throw IOException() }.single().text)
        marker.appendText("x")
        assertThrows(IOException::class.java) { cache.load(fresh) { throw IOException() } }
    }
}
