package dev.screengoated.toolbox.mobile.uiassets

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.nio.channels.FileChannel
import java.nio.file.Files
import java.nio.file.StandardOpenOption.WRITE
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import javax.crypto.KeyGenerator
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class UiAssetRetentionTest {
    @get:Rule val temporary = TemporaryFolder()
    private val root by lazy { temporary.newFolder() }
    private val receipts by lazy { temporary.newFolder() }
    private val key = KeyGenerator.getInstance("HmacSHA256").generateKey()
    private val retention by lazy { UiAssetRetention(receipts, { key }) { it.toString() } }
    private val store = VerifiedAssetPackStore

    private data class Package(val contract: UiAssetPackContract, val bytes: ByteArray)

    private fun pack(label: String): Package {
        val payload = label.encodeToByteArray()
        val archive = ByteArrayOutputStream().apply {
            ZipOutputStream(this).use { output ->
                output.putNextEntry(ZipEntry("resources/text.txt").apply { time = 0 })
                output.write(payload)
                output.closeEntry()
            }
        }.toByteArray()
        val hash = store.sha256Hex(archive)
        val size = payload.size.toLong()
        val contract = UiAssetPackContract(
            "fonts", "fonts-${hash.take(16)}.zip", "", archive.size.toLong(), hash, size,
            listOf(UiAssetFileSpec("resources/text.txt", size, store.sha256Hex(payload))),
        )
        return Package(contract, archive)
    }

    private fun install(item: Package, owner: UiAssetRetention = retention): File =
        store.install(root, item.contract, owner) { item.bytes }

    private fun payload(dir: File) = File(dir, "resources/text.txt")

    @Test
    fun manyUpdatesKeepExactlySelectedAndLastGoodIncludingAfterDowngrade() {
        val fixture = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "parity-fixtures/mobile-shell/ui-language-theme.json") }
            .first(File::isFile)
        val policy = JSONObject(fixture.readText()).getJSONObject("uiAssetRetention")
        val target = policy.getInt("selectedVersions") + policy.getInt("verifiedPreviousVersions")
        val items = (1..7).map { pack("content-$it") }
        val installed = items.map(::install)
        val parent = requireNotNull(installed.first().parentFile)
        assertEquals(target, requireNotNull(parent.listFiles()).size)
        assertEquals(installed.takeLast(2), installed.filter(File::exists))
        val rollback = items[5]
        store.install(root, rollback.contract, retention) { throw AssertionError("verified version missing") }
        install(pack("next"))
        assertTrue(installed[5].exists())
        assertFalse(installed[6].exists())
        assertEquals(target, requireNotNull(parent.listFiles()).size)
    }

    @Test
    fun failedUpdateAndChangedPreviousCannotEvictHealthyRollback() {
        val first = install(pack("first"))
        val second = install(pack("second"))
        val third = pack("third")
        assertThrows(IOException::class.java) {
            store.install(root, third.contract, retention) { byteArrayOf() }
        }
        assertTrue(first.exists() && second.exists())
        payload(second).writeText("edited")
        val active = install(third)
        assertEquals("first", payload(first).readText())
        assertEquals("edited", payload(second).readText())
        assertEquals("third", payload(active).readText())
    }

    @Test
    fun unknownSiblingExtraFilesAndModifiedContentArePreserved() {
        val first = install(pack("first"))
        val other = File(first.parentFile, "0".repeat(16)).apply { mkdir() }
        File(other, "other").writeText("unowned")
        val extra = File(first, "extra").apply { writeText("extra") }
        val second = install(pack("second"))
        install(pack("third"))
        payload(second).writeText("edited")
        install(pack("fourth"))
        assertEquals("first", payload(first).readText())
        assertEquals("extra", extra.readText())
        assertEquals("edited", payload(second).readText())
        assertEquals("unowned", File(other, "other").readText())
    }

    @Test
    fun removedPackLeavesNoFilesAndUnknownContentKeepsItsReceipt() {
        val parent = File(root, "fonts")
        retention.removePack(parent)
        install(pack("first"))
        install(pack("second"))
        retention.removePack(parent)
        assertFalse(parent.exists())
        assertEquals(0, requireNotNull(receipts.listFiles()).size)

        val extra = File(install(pack("third")), "extra").apply { writeText("extra") }
        retention.removePack(parent)
        assertEquals("extra", extra.readText())
        assertTrue(File(receipts, "fonts.bin").exists())
    }

    @Test
    fun badReceiptLostIdentityAndBusyInstallerCannotAuthorizeRemoval() {
        val first = install(pack("first"))
        val second = install(pack("second"))
        val record = File(receipts, "fonts.bin")
        val before = record.readBytes()
        FileChannel.open(File(receipts, "fonts.lock").toPath(), WRITE).use { channel ->
            channel.lock().use { install(pack("busy")) }
        }
        assertArrayEquals(before, record.readBytes())
        install(pack("unknown"), UiAssetRetention(receipts, { key }) { null })
        assertTrue(first.exists() && second.exists())
        assertArrayEquals(before, record.readBytes())
        val tampered = before.clone().also { it[0] = (it[0].toInt() xor 1).toByte() }
        record.writeBytes(tampered)
        install(pack("later"))
        assertTrue(first.exists() && second.exists())
        assertArrayEquals(tampered, record.readBytes())
    }

    @Test
    fun symlinkedResourceDirectoryIsNeverFollowed() {
        val first = install(pack("first"))
        val outside = temporary.newFolder()
        val path = File(first, "resources")
        val genuine = File(first, "original")
        assertTrue(path.renameTo(genuine))
        val external = File(outside, "text.txt").apply { writeText("first") }
        val result = runCatching { Files.createSymbolicLink(path.toPath(), outside.toPath()) }
        assumeTrue(result.isSuccess)
        try {
            assertFalse(store.verifyDirectory(first, pack("first").contract))
            install(pack("second"))
            install(pack("third"))
            assertEquals("first", external.readText())
            assertTrue(Files.isSymbolicLink(path.toPath()))
        } finally {
            Files.deleteIfExists(path.toPath())
        }
    }
}
