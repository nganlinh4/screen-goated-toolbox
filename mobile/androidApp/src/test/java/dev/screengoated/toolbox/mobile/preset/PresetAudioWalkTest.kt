package dev.screengoated.toolbox.mobile.preset

import android.content.Context
import android.content.ContextWrapper
import dev.screengoated.toolbox.mobile.shared.preset.BlockType
import dev.screengoated.toolbox.mobile.shared.preset.ProcessingBlock
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files

class PresetAudioWalkTest {
    private val keys = ApiKeys(geminiKey = "test-gemini", groqKey = "test-groq")
    private val settings = PresetRuntimeSettings()
    private val cache = Files.createTempDirectory("preset-audio-walk").toFile()
    private val fixture = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).absoluteFile) {
        it.parentFile
    }.map { File(it, "parity-fixtures/preset-system/retry-runtime.json") }.first(File::exists)
        .let { JSONObject(it.readText()).getJSONObject("audio_retry") }

    @Before
    fun startClean() = clearPresetModelCircuitsForTest()

    @After
    fun cleanUp() {
        clearPresetModelCircuitsForTest()
        cache.deleteRecursively()
    }

    @Test
    fun recordingMovesOnlyToModelsThatDoTheSameJob() {
        val transcribers = fixture.getJSONArray("transcription_order").strings()
        val instructed = fixture.getJSONArray("instruction_order").strings()
        assertEquals(transcribers, GeneratedPresetModelCatalogData.audioTranscriptionModelChain)
        assertEquals(instructed, GeneratedPresetModelCatalogData.audioInstructionModelChain)
        assertTrue(transcribers.all(PresetModelCatalog::isNonLlm))
        assertTrue(instructed.none(PresetModelCatalog::isNonLlm))
        val cases = fixture.getJSONArray("chosen_model_cases")
        for (index in 0 until cases.length()) {
            val case = cases.getJSONObject(index)
            // An unknown saved model is refused before any order exists.
            val chosen = PresetModelCatalog.getById(case.getString("chosen")) ?: continue
            assertEquals(chosen.id, case.getJSONArray("takes_over").strings(), takesOver(chosen, emptySet(), keys))
        }
    }

    @Test
    fun blockedAndUnavailableProvidersNeverReceiveTheRecording() {
        val chosen = requireNotNull(PresetModelCatalog.getById("google-gemini-3-5-transcribe-live-audio"))
        assertEquals(
            listOf("google-gemini-3-5-transcribe-audio"),
            takesOver(chosen, setOf(PresetModelProvider.GROQ), keys),
        )
        assertEquals(
            listOf("groq-whisper-large-v3-audio", "groq-whisper-large-v3-turbo-audio"),
            takesOver(chosen, emptySet(), keys.copy(geminiKey = "")),
        )
    }

    @Test
    fun allowedSilenceGrowsWithTheRecordingAndTheModel() {
        val limits = fixture.getJSONObject("silence_after_upload")
        assertEquals(limits.getLong("minimum_ms"), MINIMUM_AUDIO_SILENCE_MILLIS)
        assertEquals(limits.getLong("latency_multiplier"), AUDIO_SILENCE_LATENCY_MULTIPLIER)
        assertEquals(limits.getLong("wav_bytes_per_ms"), WAV_BYTES_PER_SILENCE_MILLI)
        val cases = limits.getJSONArray("cases")
        for (index in 0 until cases.length()) {
            val case = cases.getJSONObject(index)
            val model = requireNotNull(PresetModelCatalog.getById(case.getString("model_id")))
            val policy = audioRequestDeadlinePolicy(model, case.getInt("wav_bytes"))
            assertEquals(model.id, case.getLong("limit_ms"), policy.firstTokenTimeoutMillis)
            assertEquals(model.id, case.getLong("limit_ms"), policy.responseStartTimeoutMillis)
            assertTrue(policy.attemptTimeoutMillis > policy.firstTokenTimeoutMillis)
        }
    }

    @Test
    fun failingProviderHandsTheRecordingToTheNextModel() = runBlocking {
        val hosts = mutableListOf<String>()
        val fallbacks = mutableListOf<String>()
        val client = audioClient { host ->
            hosts += host
            if (host.contains("groq")) 503 to "busy" else 200 to geminiReply("words")
        }
        val answer = client.transcribeAlongChain(
            block("groq-whisper-large-v3-audio"), "", wav, keys, settings, "en",
            streamingEnabled = true, onFallback = { fallbacks += it.id },
        )
        assertEquals("words", answer.text)
        assertEquals("google-gemini-3-5-transcribe-audio", answer.model.id)
        assertEquals(listOf("google-gemini-3-5-transcribe-audio"), fallbacks)
        assertEquals(listOf("api.groq.com", "generativelanguage.googleapis.com"), hosts)
    }

    @Test
    fun recordingWithoutSpeechIsTheAnswerAndBenchesNoModel() = runBlocking {
        for ((id, reply) in listOf(
            "groq-whisper-large-v3-audio" to """{"text":" "}""",
            "google-gemini-3-5-transcribe-audio" to geminiReply(""),
        )) {
            var calls = 0
            val client = audioClient { calls++; 200 to reply }
            repeat(2) {
                val error = runCatching {
                    client.transcribeAlongChain(block(id), "", wav, keys, settings, "en", streamingEnabled = true)
                }.exceptionOrNull()
                assertTrue("$id: $error", error is PresetNoSpeech)
                assertEquals(
                    "No speech was heard in the recording.",
                    presetStepMessage(requireNotNull(error), "en", "Transcribe"),
                )
            }
            assertEquals(id, 2, calls)
            assertNull(presetModelCircuitSkipReason(id))
        }
    }

    private fun takesOver(
        chosen: PresetModelDescriptor,
        blocked: Set<PresetModelProvider>,
        keys: ApiKeys,
    ): List<String> {
        val failed = mutableListOf(chosen.id)
        val order = audioRetryOrder(chosen, keys, settings) ?: return emptyList()
        while (true) failed += order.next(chosen.id, failed, blocked)?.id ?: return failed.drop(1)
    }

    private fun audioClient(reply: (String) -> Pair<Int, String>): AudioApiClient {
        val context = object : ContextWrapper(null) {
            override fun getApplicationContext(): Context = this
            override fun getCacheDir(): File = cache
        }
        return AudioApiClient(context, OkHttpClient.Builder().addInterceptor { chain ->
            val (code, body) = reply(chain.request().url.host)
            Response.Builder().request(chain.request()).protocol(Protocol.HTTP_1_1).code(code).message("test")
                .body(body.toResponseBody()).build()
        }.build())
    }

    private fun geminiReply(text: String): String = JSONObject().put(
        "candidates",
        JSONArray().put(
            JSONObject().put("finishReason", "STOP").put(
                "content",
                JSONObject().put("parts", JSONArray().put(JSONObject().put("text", text))),
            ),
        ),
    ).toString()

    private fun block(model: String) = ProcessingBlock(id = "audio", blockType = BlockType.AUDIO, model = model)

    private fun JSONArray.strings(): List<String> = List(length(), ::getString)

    private companion object {
        val wav = ByteArray(3_200)
    }
}
