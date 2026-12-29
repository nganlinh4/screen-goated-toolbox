package dev.screengoated.toolbox.mobile.uiassets

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class UiAssetStoresTest {
    @Test
    fun installGateCoalescesRequestsAndRetriesAfterTransientFailure() {
        val gate = InstallGate()
        check(gate.begin(0))
        check(!gate.begin(1))
        gate.failed(2)
        check(!gate.begin(3))
        check(gate.begin(11_000_000_000))
        check(!gate.begin(50_000_000_000))
    }

    @Test
    fun trackedDeliveryContractsParseAndValidate() {
        val repo = repoRoot()
        val fonts = VerifiedAssetPackStore.parsePackContract(
            manifestBytes = File(repo, "component-delivery/fonts-v1.json").readBytes(),
            sectionKey = "android",
            expectedId = "product-fonts-android",
            assetPrefix = "sgt-fonts-android-v1",
        )
        assertEquals(2, fonts.files.size)

        val resultAssets = VerifiedAssetPackStore.parsePackContract(
            manifestBytes = File(repo, "component-delivery/result-assets-v1.json").readBytes(),
            sectionKey = "resultAssets",
            expectedId = "result-rendering-assets",
            assetPrefix = "sgt-result-assets-v1",
        )
        assertEquals(24, resultAssets.files.size)

        val promptDj = VerifiedAssetPackStore.parsePackContract(
            manifestBytes = File(repo, "component-delivery/android-web-assets-v1.json").readBytes(),
            sectionKey = "promptDj",
            expectedId = "android-prompt-dj-web",
            assetPrefix = "sgt-android-prompt-dj-v1",
        )
        assertEquals(7, promptDj.files.size)

        val modelViewer = VerifiedAssetPackStore.parsePackContract(
            manifestBytes = File(repo, "component-delivery/android-web-assets-v1.json").readBytes(),
            sectionKey = "creationModelViewer",
            expectedId = "android-model-viewer-web",
            assetPrefix = "sgt-android-model-viewer-v1",
        )
        assertEquals(3, modelViewer.files.size)
    }

    @Test
    fun zipVerificationAcceptsExactPayloadAndRejectsTampering() {
        val payload = "hello-font-pack".encodeToByteArray()
        val zipBytes = ByteArrayOutputStream().apply {
            ZipOutputStream(this).use { zos ->
                zos.putNextEntry(ZipEntry("assets/file.txt"))
                zos.write(payload)
                zos.closeEntry()
            }
        }.toByteArray()
        val contract = UiAssetPackContract(
            id = "test-pack",
            asset = "test-${VerifiedAssetPackStore.sha256Hex(zipBytes).take(16)}.zip",
            downloadUrl = "https://github.com/nganlinh4/screen-goated-toolbox/releases/download/sgt-runtime-bundles/test.zip",
            sizeBytes = zipBytes.size.toLong(),
            sha256 = VerifiedAssetPackStore.sha256Hex(zipBytes),
            unpackedSizeBytes = payload.size.toLong(),
            files = listOf(
                UiAssetFileSpec(
                    path = "assets/file.txt",
                    sizeBytes = payload.size.toLong(),
                    sha256 = VerifiedAssetPackStore.sha256Hex(payload),
                ),
            ),
        )
        val extracted = VerifiedAssetPackStore.verifyAndExtractZip(zipBytes, contract)
        assertArrayEquals(payload, extracted["assets/file.txt"])

        val tampered = contract.copy(
            files = listOf(contract.files[0].copy(sha256 = "0".repeat(64))),
        )
        assertThrows(IOException::class.java) {
            VerifiedAssetPackStore.verifyAndExtractZip(zipBytes, tampered)
        }
        assertTrue(VerifiedAssetPackStore.resolveSafeFile(File("."), "../escape") == null)
    }

    private fun repoRoot(): File {
        val cwd = File(requireNotNull(System.getProperty("user.dir"))).canonicalFile
        return generateSequence(cwd) { it.parentFile }
            .take(8)
            .first { File(it, "component-delivery/fonts-v1.json").isFile }
    }
}
