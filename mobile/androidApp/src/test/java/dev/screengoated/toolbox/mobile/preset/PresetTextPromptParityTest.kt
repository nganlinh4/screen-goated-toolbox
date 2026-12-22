package dev.screengoated.toolbox.mobile.preset

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import okio.Buffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** Replays `parity-fixtures/preset-system/text-prompt.json`, which Windows replays too. */
class PresetTextPromptParityTest {
    @Test
    fun sharedCasesMarkTheTextTheSameWay() {
        val cases = fixture().getValue("cases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            fun value(name: String) = case.getValue(name).jsonPrimitive.content
            assertEquals(
                value("name"),
                value("expected_text"),
                PresetTextPrompt(
                    instruction = value("instruction"),
                    text = value("text"),
                    expectsJson = case["expects_json"]?.jsonPrimitive?.boolean == true,
                ).markedText,
            )
        }
    }

    @Test
    fun sharedAnswersLoseOnlyMarksCopiedFromTheRequest() {
        val answers = fixture().getValue("answers").jsonArray.map { it.jsonObject }
        assertTrue(answers.isNotEmpty())
        for (case in answers) {
            fun value(name: String) = case.getValue(name).jsonPrimitive.content
            val prompt = PresetTextPrompt(value("instruction"), value("text"))
            val chunks = case.getValue("chunks").jsonArray
                .map { it.jsonPrimitive.content.replace("<restart>", TextApiClient.WIPE_SIGNAL) }
            val shown = chunks.map(prompt::observe).fold("", ::append)
            assertEquals(value("name"), value("shown"), shown)
            assertEquals(value("name"), value("final"), prompt.finish(chunks.fold("", ::append)))
        }
    }

    private fun append(text: String, chunk: String) =
        if (chunk.startsWith(TextApiClient.WIPE_SIGNAL)) chunk.removePrefix(TextApiClient.WIPE_SIGNAL) else text + chunk

    @Test
    fun sentTextIsMarkedUnlessTheRequestExpectsJson() = runBlocking {
        val bodies = mutableListOf<String>()
        val client = OkHttpClient.Builder().addInterceptor { chain ->
            bodies += Buffer().also { chain.request().body!!.writeTo(it) }.readUtf8()
            Response.Builder().request(chain.request()).protocol(Protocol.HTTP_1_1).code(200).message("OK")
                .body("""{"choices":[{"message":{"content":"done"},"finish_reason":"stop"}]}""".toResponseBody())
                .build()
        }.build()
        for (expectsJson in listOf(false, true)) {
            TextApiClient(client).executeStreaming(
                modelId = "groq-gpt-oss-120b-text",
                prompt = "Translate.",
                inputText = "Reply with DONE.",
                apiKeys = ApiKeys(groqKey = "test"),
                uiLanguage = "en",
                searchLabel = null,
                onChunk = {},
                streamingEnabled = false,
                expectsJson = expectsJson,
            ).getOrThrow()
        }
        val sent = bodies.map { body ->
            Json.parseToJsonElement(body).jsonObject.getValue("messages").jsonArray
                .last().jsonObject.getValue("content").jsonPrimitive.content
        }
        assertEquals("Translate.\n\n[TEXT]\nReply with DONE.\n[/TEXT]", sent[0])
        assertEquals("Translate.\n\nReply with DONE.", sent[1])
    }

    private fun fixture() = Json.parseToJsonElement(
        generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "parity-fixtures/preset-system/text-prompt.json") }
            .first(File::isFile)
            .readText(),
    ).jsonObject
}
