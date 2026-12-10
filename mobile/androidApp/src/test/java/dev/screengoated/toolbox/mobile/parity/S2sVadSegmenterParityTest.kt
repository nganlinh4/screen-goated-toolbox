package dev.screengoated.toolbox.mobile.parity

import dev.screengoated.toolbox.mobile.service.FRAME_SAMPLES
import dev.screengoated.toolbox.mobile.service.S2sVadCut
import dev.screengoated.toolbox.mobile.service.S2sVadSegmenter
import dev.screengoated.toolbox.mobile.service.S2sVadStep
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.float
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths

/**
 * Replays parity-fixtures/gemini-s2s-vad/segmentation.json, which the Windows
 * `VadSegmenter` (src/api/realtime_audio/s2s/vad.rs) replays too: segment
 * boundaries, sample content, and the learned noise floor and threshold.
 * See .claude/parity/gemini-s2s-vad.md.
 */
class S2sVadSegmenterParityTest {
    private val json = Json { ignoreUnknownKeys = true }

    private data class Expected(val startSample: Long, val sampleCount: Int, val speechFrames: Int)

    @Test
    fun segmenterMatchesGoldenFixture() {
        val doc = json.parseToJsonElement(
            Files.readAllBytes(fixturePath()).decodeToString(),
        ).jsonObject
        for (caseElement in doc["cases"]!!.jsonArray) {
            val case = caseElement.jsonObject
            val name = case["name"]!!.jsonPrimitive.content
            val stream = buildStream(case)
            val segmenter = S2sVadSegmenter()
            var speechStarts = 0
            val cuts = mutableListOf<S2sVadCut>()
            val wholeFrames = stream.size / FRAME_SAMPLES
            for (index in 0 until wholeFrames) {
                val frame = stream.copyOfRange(index * FRAME_SAMPLES, (index + 1) * FRAME_SAMPLES)
                when (val step = segmenter.pushFrame(frame)) {
                    S2sVadStep.Buffered -> Unit
                    S2sVadStep.SpeechStarted -> speechStarts++
                    is S2sVadStep.Cut -> cuts += step.cut
                }
            }
            val noiseFloor = segmenter.noiseFloor
            val threshold = segmenter.speechThreshold
            segmenter.finish(stream.copyOfRange(wholeFrames * FRAME_SAMPLES, stream.size))
                ?.let { cuts += it }

            val expect = case["expect"]!!.jsonObject
            assertEquals("$name speech starts", expect["speechStarts"]!!.jsonPrimitive.int, speechStarts)
            val expectedSegments = expect["segments"]!!.jsonArray.map { element ->
                val segment = element.jsonObject
                Expected(
                    startSample = segment["startSample"]!!.jsonPrimitive.long,
                    sampleCount = segment["sampleCount"]!!.jsonPrimitive.int,
                    speechFrames = segment["speechFrames"]!!.jsonPrimitive.int,
                )
            }
            val actualSegments = cuts.map { Expected(it.startSample, it.samples.size, it.speechFrames) }
            assertEquals("$name segments", expectedSegments, actualSegments)
            for (cut in cuts) {
                val start = cut.startSample.toInt()
                assertArrayEquals(
                    "$name segment content must be the source slice",
                    stream.copyOfRange(start, start + cut.samples.size),
                    cut.samples,
                )
            }
            assertEquals("$name noise floor", expect["noiseFloor"]!!.jsonPrimitive.float, noiseFloor, 1e-5f)
            assertEquals(
                "$name speech threshold",
                expect["speechThreshold"]!!.jsonPrimitive.float,
                threshold,
                1e-5f,
            )
        }
    }

    /** Square wave alternating by global sample index, as the fixture defines it. */
    private fun buildStream(case: JsonObject): ShortArray {
        val samples = ArrayList<Short>()
        fun pushWave(amplitude: Int, count: Int) {
            repeat(count) {
                val value = if (samples.size % 2 == 0) amplitude else -amplitude
                samples += value.toShort()
            }
        }
        for (block in case["frames"]!!.jsonArray) {
            val obj = block.jsonObject
            pushWave(obj["amplitude"]!!.jsonPrimitive.int, obj["frames"]!!.jsonPrimitive.int * FRAME_SAMPLES)
        }
        pushWave(
            case["tailAmplitude"]?.jsonPrimitive?.int ?: 0,
            case["tailSamples"]?.jsonPrimitive?.int ?: 0,
        )
        return samples.toShortArray()
    }

    private fun fixturePath(): Path {
        val candidates = listOf(
            Paths.get("..", "parity-fixtures", "gemini-s2s-vad", "segmentation.json"),
            Paths.get("..", "..", "parity-fixtures", "gemini-s2s-vad", "segmentation.json"),
            Paths.get("parity-fixtures", "gemini-s2s-vad", "segmentation.json"),
        )
        return candidates.firstOrNull { Files.exists(it) }
            ?: error("Missing gemini-s2s-vad segmentation fixture. Tried: $candidates")
    }
}
