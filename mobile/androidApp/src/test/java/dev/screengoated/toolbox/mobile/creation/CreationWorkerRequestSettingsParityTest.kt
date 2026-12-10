package dev.screengoated.toolbox.mobile.creation

import java.io.File
import java.security.MessageDigest
import kotlin.io.path.createTempDirectory
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Replays `parity-fixtures/image-to-3d/worker-request-settings.json` against the
 * Android worker request: the shared topology resolver every request builder
 * uses, and recovery validation of a serialized request.
 */
class CreationWorkerRequestSettingsParityTest {
    private val json = Json { encodeDefaults = true }

    @Test
    fun `topology cases resolve or reject like the shared fixture`() = withRoot { root ->
        for (entry in fixture().getValue("topologyCases").jsonArray) {
            val case = entry.jsonObject
            val key = caseKey(case)
            val mode = CreationGenerationMode.fromWireName(case.getValue("mode").jsonPrimitive.content)
            val autoSegment = case.getValue("autoSegment").jsonPrimitive.boolean
            val requested = case.getValue("topology").jsonPrimitive.contentOrNull
            val expected = case.getValue("expected").jsonPrimitive.contentOrNull
            val restored = restoredRequest(root, key, mode, autoSegment, requested)
            val recovered = validateRestoredCreationRequest(root, restored, ::sizeOf, ::sha256)
            val observed = runCatching { CreationContract.initialTopology(mode, autoSegment, requested) }
                .getOrNull()
                ?.takeIf { recovered }
            if (key in KNOWN_ANDROID_DIVERGENCES) {
                assertNotEquals("$key now matches the fixture; remove it from KNOWN_ANDROID_DIVERGENCES", expected, observed)
            } else {
                assertEquals(key, expected, observed)
            }
            if (expected != null) {
                val roundTrip = json.decodeFromString<CreationWorkerRequest>(json.encodeToString(restored))
                assertEquals(key, requested, roundTrip.topology)
            }
        }
    }

    @Test
    fun `separation levels survive recovery and invalid levels are rejected`() = withRoot { root ->
        val fixture = fixture()
        for (level in fixture.getValue("segmentationLevels").jsonArray.map { it.jsonPrimitive.content }) {
            val request = restoredRequest(root, "level-$level", CreationGenerationMode.QUALITY, true, null, level)
            assertTrue(level, validateRestoredCreationRequest(root, request, ::sizeOf, ::sha256))
            val roundTrip = json.decodeFromString<CreationWorkerRequest>(json.encodeToString(request))
            assertEquals(level, roundTrip.segmentationLevel)
        }

        val current = restoredRequest(root, "legacy-level", CreationGenerationMode.QUALITY, true, null, "simple")
        val legacyJson = JsonObject(json.encodeToJsonElement(CreationWorkerRequest.serializer(), current).jsonObject - "segmentationLevel")
        val legacy = json.decodeFromJsonElement(CreationWorkerRequest.serializer(), legacyJson)
        assertEquals(fixture.getValue("legacySegmentationLevel").jsonPrimitive.content, legacy.segmentationLevel)

        val invalidLevel = fixture.getValue("invalidSegmentationLevel").jsonPrimitive.content
        val invalid = restoredRequest(root, "invalid-level", CreationGenerationMode.QUALITY, true, null, invalidLevel)
        assertFalse(validateRestoredCreationRequest(root, invalid, ::sizeOf, ::sha256))
    }

    private fun restoredRequest(
        root: File,
        key: String,
        mode: CreationGenerationMode,
        autoSegment: Boolean,
        topology: String?,
        segmentationLevel: String = "detailed",
    ): CreationWorkerRequest {
        val jobId = "3d_${key.replace(Regex("[^a-z0-9]+"), "_")}"
        val input = File(root, "creation/job-inputs/$jobId/source.png").apply {
            requireNotNull(parentFile).mkdirs()
            writeText("reference")
        }
        val output = reserveCreationStagingFile(File(root, "creation/staging/3d"), "$jobId.glb")
        val unsigned = CreationDeliveryTestFixture.request(jobId, "dispatch_$jobId").copy(
            imagePath = input.absolutePath,
            sourceDescriptors = listOf(CreationSourceDescriptor(input.absolutePath, input.length(), sha256(input.absolutePath))),
            outputPath = output.absolutePath,
            outputName = output.name,
            acceptedAtMs = 1L,
            deadlineAtMs = 1L + CreationContract.MAXIMUM_JOB_RUNTIME_MS,
            generationMode = mode.wireName,
            polycount = CreationContract.DEFAULT_POLYCOUNT,
            autoSegment = autoSegment,
            topology = topology,
            segmentationLevel = segmentationLevel,
        )
        return unsigned.copy(requestFingerprint = creationRequestFingerprint(unsigned))
    }

    private fun caseKey(case: JsonObject): String = listOf("mode", "autoSegment", "topology")
        .joinToString("/") { case.getValue(it).jsonPrimitive.contentOrNull ?: "null" }

    private fun sizeOf(path: String): Long = File(path).length()

    private fun sha256(path: String): String = MessageDigest.getInstance("SHA-256")
        .digest(File(path).readBytes())
        .joinToString("") { "%02x".format(it) }

    private fun withRoot(block: (File) -> Unit) {
        val root = createTempDirectory("creation-worker-settings").toFile()
        try {
            block(root)
        } finally {
            root.deleteRecursively()
        }
    }

    private fun fixture(): JsonObject {
        val root = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).absoluteFile) { it.parentFile }
            .first { File(it, "parity-fixtures").isDirectory }
        return json.parseToJsonElement(
            File(root, "parity-fixtures/image-to-3d/worker-request-settings.json").readText(),
        ).jsonObject
    }

    private companion object {
        /**
         * Cases the fixture rejects before submission, while Android still
         * coerces the topology and recovery accepts the request. Each entry is
         * a reported parity defect; delete it once Android rejects the case.
         */
        val KNOWN_ANDROID_DIVERGENCES = setOf(
            "quality/true/quad",
            "quality/false/invalid",
            "fast/false/quad",
        )
    }
}
