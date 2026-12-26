package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.preset.BlockType
import dev.screengoated.toolbox.mobile.shared.preset.DefaultPresets
import dev.screengoated.toolbox.mobile.shared.preset.PRESET_SEARCH_MODEL_ID
import dev.screengoated.toolbox.mobile.shared.preset.ProcessingBlock
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.OkHttpClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths

class TextApiClientTest {
    private val json = Json { ignoreUnknownKeys = true }
    private val client = TextApiClient(OkHttpClient())

    @Test
    fun fixtureResolutionMatchesWindowsParityContract() {
        fixtureCases().forEach { case ->
            val resolved = client.debugResolveTextRequest(case.modelId)
            assertEquals(case.provider, resolved.provider.name)
            assertEquals(case.apiModel, resolved.apiModel)
            assertEquals(case.supportsSearch, resolved.supportsSearch)
            case.thinkingLevel?.let { expected ->
                assertEquals(
                    expected,
                    resolved.geminiThinkingConfig?.get("thinkingLevel"),
                )
            }
            case.thinkingIncludeThoughts?.let { expected ->
                assertEquals(
                    expected,
                    resolved.geminiThinkingConfig?.get("includeThoughts"),
                )
            }
            case.thinkingBudget?.let { expected ->
                assertEquals(
                    expected,
                    resolved.geminiThinkingConfig?.get("thinkingBudget"),
                )
            }
        }
    }

    @Test
    fun outputNormalizationMatchesWindowsParityContract() {
        val root = json.parseToJsonElement(Files.readAllBytes(fixturePath()).decodeToString()).jsonObject
        val contract = root.getValue("output_normalization").jsonObject
        assertEquals(
            listOf("text-to-text", "refinement", "image-to-text"),
            contract.getValue("scopes").jsonArray.map { it.jsonPrimitive.content },
        )
        assertTrue(contract.getValue("restart_on_transport_replacement").jsonPrimitive.boolean)
    }

    @Test
    fun groqGptOssRequestBodyUsesCatalogApiModel() {
        val payload = json.parseToJsonElement(
            client.debugBuildRequestBody(
                modelId = "groq-gpt-oss-120b-text",
                prompt = "Translate to Vietnamese.",
                inputText = "Hello",
            ),
        ).jsonObject

        assertEquals(
            "openai/gpt-oss-120b",
            payload.getValue("model").jsonPrimitive.content,
        )
        assertTrue(payload.getValue("stream").jsonPrimitive.boolean)
        assertEquals("low", payload.getValue("reasoning_effort").jsonPrimitive.content)
    }

    @Test
    fun geminiRequestBodyCarriesThinkingConfigWithoutImplicitSearchTools() {
        val payload = json.parseToJsonElement(
            client.debugBuildRequestBody(
                modelId = "google-gemini-3-flash-text",
                prompt = "Summarize this.",
                inputText = "Hello",
            ),
        ).jsonObject

        val generationConfig = payload.getValue("generationConfig").jsonObject
        assertEquals(
            "MINIMAL",
            generationConfig.getValue("thinkingConfig").jsonObject
                .getValue("thinkingLevel")
                .jsonPrimitive
                .content,
        )
        assertFalse(
            generationConfig.getValue("thinkingConfig").jsonObject
                .containsKey("includeThoughts"),
        )
        assertFalse(payload.containsKey("tools"))
    }

    @Test
    fun explicitGeminiSearchRequestEnablesOnlyGoogleSearch() {
        val payload = json.parseToJsonElement(
            client.debugBuildRequestBody(
                modelId = "google-gemini-robotics-er-2-text",
                prompt = "Search for current information.",
                inputText = "Gemini API",
                searchEnabled = true,
            ),
        ).jsonObject

        assertEquals(
            setOf("google_search"),
            payload.getValue("tools").jsonArray
                .flatMap { it.jsonObject.keys }
                .toSet(),
        )
    }

    @Test
    fun explicitGroqSearchRequestUsesBrowserSearchOnly() {
        val modelId = "groq-gpt-oss-120b-text"
        val ordinary = json.parseToJsonElement(
            client.debugBuildRequestBody(modelId, "Answer.", "Question"),
        ).jsonObject
        assertFalse(ordinary.containsKey("tools"))

        val search = json.parseToJsonElement(
            client.debugBuildRequestBody(
                modelId, "Search.", "Question", searchEnabled = true,
            ),
        ).jsonObject
        assertEquals("browser_search", search.getValue("tools").jsonArray[0]
            .jsonObject.getValue("type").jsonPrimitive.content)
        assertEquals("required", search.getValue("tool_choice").jsonPrimitive.content)
        assertEquals("low", search.getValue("reasoning_effort").jsonPrimitive.content)
    }

    private fun foldStreamChunks(chunks: List<String>): String {
        val visible = StringBuilder()
        for (chunk in chunks) {
            if (chunk.startsWith(TextApiClient.WIPE_SIGNAL)) {
                visible.setLength(0)
                visible.append(chunk.removePrefix(TextApiClient.WIPE_SIGNAL))
            } else {
                visible.append(chunk)
            }
        }
        return visible.toString()
    }

    @Test
    fun groqRequiredToolChoiceFailureRetriesOnceWithAutoAndReplacesStaleOutput() = runBlocking {
        val model = client.resolveModel("groq-gpt-oss-120b-text")
        val err = """{"error":{"code":"tool_use_failed","message":"Tool choice is required, but model did not call a tool"}}"""
        val scenarios = listOf(
            Triple("sse_error_before_output", true, "200 OK" to "data: $err\n\n"),
            Triple("http_400_before_output", false, "400 Bad Request" to err),
            Triple(
                "sse_partial_text_then_error",
                true,
                "200 OK" to "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"stale \"}}]}\n\ndata: $err\n\n",
            ),
            Triple(
                "sse_reasoning_only_then_error",
                true,
                "200 OK" to "data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\"checking...\"}}]}\n\ndata: $err\n\n",
            ),
        )

        for ((label, streaming, firstAttempt) in scenarios) {
            val observedChoices = mutableListOf<String>()
            val server = java.net.ServerSocket(0, 4, java.net.InetAddress.getByName("127.0.0.1"))
            val endpoint = "http://127.0.0.1:${server.localPort}/completions"
            val worker = Thread {
                server.use { srv ->
                    srv.soTimeout = 5_000
                    while (observedChoices.size < 2) {
                        srv.accept().use { socket ->
                            socket.soTimeout = 2_000
                            val input = socket.getInputStream().bufferedReader(Charsets.UTF_8)
                            var contentLength = 0
                            while (true) {
                                val line = input.readLine() ?: break
                                if (line.isEmpty()) break
                                if (line.startsWith("Content-Length:", ignoreCase = true)) {
                                    contentLength = line.substringAfter(':').trim().toInt()
                                }
                            }
                            val chars = CharArray(contentLength)
                            var read = 0
                            while (read < contentLength) {
                                val n = input.read(chars, read, contentLength - read)
                                if (n < 0) break
                                read += n
                            }
                            val bodyJson = org.json.JSONObject(String(chars, 0, read))
                            observedChoices.add(bodyJson.optString("tool_choice"))
                            val (status, respBody) = if (observedChoices.size == 1) {
                                firstAttempt
                            } else if (streaming) {
                                "200 OK" to "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"fresh\"}}]}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\" answer\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
                            } else {
                                "200 OK" to """{"choices":[{"message":{"content":"fresh answer"},"finish_reason":"stop"}]}"""
                            }
                            val bytes = respBody.toByteArray(Charsets.UTF_8)
                            val out = socket.getOutputStream()
                            out.write(
                                "HTTP/1.1 $status\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
                                    .toByteArray(Charsets.US_ASCII),
                            )
                            out.write(bytes)
                            out.flush()
                        }
                    }
                }
            }
            worker.start()

            val chunks = mutableListOf<String>()
            val result = client.streamOpenAiCompatible(
                endpoint = endpoint,
                apiKey = "synthetic-key",
                providerName = "Groq",
                model = model,
                prompt = "Calculate from text",
                inputText = "Pro is 29, Team is 84",
                uiLanguage = "en",
                onChunk = { chunks.add(it) },
                streamingEnabled = streaming,
                searchEnabled = true,
            )
            worker.join(5_000)
            assertEquals(label, listOf("required", "auto"), observedChoices)
            assertEquals(label, "fresh answer", result)
            assertEquals(label, "fresh answer", foldStreamChunks(chunks))
            if (label == "sse_partial_text_then_error" || label == "sse_reasoning_only_then_error") {
                assertTrue(
                    "$label: expected WIPE_SIGNAL replacement in $chunks",
                    chunks.any { it.startsWith(TextApiClient.WIPE_SIGNAL) },
                )
            } else {
                assertFalse(
                    "$label: unexpected WIPE_SIGNAL in $chunks",
                    chunks.any { TextApiClient.WIPE_SIGNAL in it },
                )
            }
            assertFalse("$label: must not show sources when model did not search", "[¹]" in result)
            assertFalse("$label: must not show sources divider when model did not search", "---" in result)
        }

        // Second required-tool failure stops after at most one retry.
        val observedChoices = mutableListOf<String>()
        val server = java.net.ServerSocket(0, 4, java.net.InetAddress.getByName("127.0.0.1"))
        val endpoint = "http://127.0.0.1:${server.localPort}/completions"
        val worker = Thread {
            server.use { srv ->
                srv.soTimeout = 5_000
                while (observedChoices.size < 2) {
                    srv.accept().use { socket ->
                        socket.soTimeout = 2_000
                        val input = socket.getInputStream().bufferedReader(Charsets.UTF_8)
                        var contentLength = 0
                        while (true) {
                            val line = input.readLine() ?: break
                            if (line.isEmpty()) break
                            if (line.startsWith("Content-Length:", ignoreCase = true)) {
                                contentLength = line.substringAfter(':').trim().toInt()
                            }
                        }
                        val chars = CharArray(contentLength)
                        var read = 0
                        while (read < contentLength) {
                            val n = input.read(chars, read, contentLength - read)
                            if (n < 0) break
                            read += n
                        }
                        val bodyJson = org.json.JSONObject(String(chars, 0, read))
                        observedChoices.add(bodyJson.optString("tool_choice"))
                        val bytes = "data: $err\n\n".toByteArray(Charsets.UTF_8)
                        val out = socket.getOutputStream()
                        out.write(
                            "HTTP/1.1 200 OK\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
                                .toByteArray(Charsets.US_ASCII),
                        )
                        out.write(bytes)
                        out.flush()
                    }
                }
            }
        }
        worker.start()
        var failed: Exception? = null
        try {
            client.streamOpenAiCompatible(
                endpoint = endpoint,
                apiKey = "synthetic-key",
                providerName = "Groq",
                model = model,
                prompt = "Calculate from text",
                inputText = "Pro is 29, Team is 84",
                uiLanguage = "en",
                onChunk = {},
                streamingEnabled = true,
                searchEnabled = true,
            )
        } catch (ex: Exception) {
            failed = ex
        }
        worker.join(5_000)
        assertEquals(listOf("required", "auto"), observedChoices)
        assertTrue("expected retry exhaustion error", isRequiredToolChoiceError(failed?.message))
    }

    @Test
    fun builtInSearchBlocksAuthorizeSearchExplicitly() {
        val blocks = DefaultPresets.all.flatMap { it.blocks }
        assertTrue(blocks.any { it.searchEnabled })
        blocks.forEach { block ->
            assertEquals(block.id, block.model == PRESET_SEARCH_MODEL_ID, block.searchEnabled)
        }
    }

    @Test
    fun searchCapabilityUsesExactCatalogProfiles() {
        for (modelId in listOf("google-gemini-robotics-er-2-text", "groq-gpt-oss-120b-text")) {
            assertTrue(modelId, PresetModelCatalog.supportsSearchById(modelId))
        }
        for (modelId in listOf(
            "google-gemini-3-1-flash-lite-text",
            "google-gemini-3-8-flash-text",
            "google-gemini-4-hydrogen-text",
            "groq-gpt-oss-20b-text",
            "google-gemma-4-31b-text",
            "google-gemini-3-1-live-text",
            "groq-compound-mini-search",
            "groq-compound-search",
            "unknown-compound-text",
        )) {
            assertFalse(modelId, PresetModelCatalog.supportsSearchById(modelId))
        }
    }

    @Test
    fun searchMarkerFollowsSearchCapabilityWithoutEnablingDefaultTools() {
        val fixture = json.parseToJsonElement(
            Files.readAllBytes(modelPresentationFixturePath()).decodeToString(),
        ).jsonObject
        val expected = fixture.getValue("search_marker")
            .jsonObject
            .getValue("built_in_model_ids")
            .jsonArray
            .map { it.jsonPrimitive.content }
            .sorted()
        val actual = PresetModelCatalog.models
            .filter { PresetModelCatalog.supportsSearchById(it.id) }
            .map { it.id }
            .sorted()
        assertEquals(expected, actual)

        for (modelId in listOf("google-gemini-robotics-er-2-text", "groq-gpt-oss-120b-text")) {
            assertTrue(modelId, PresetModelCatalog.supportsSearchById(modelId))
            assertFalse(
                modelId,
                PresetModelCatalog.searchToolEnabledByDefaultById(modelId),
            )
        }
    }

    @Test
    fun openRouterParticleUsesNestedReasoningPolicy() {
        val payload = openAiPayload(
            provider = PresetModelProvider.OPENROUTER,
            fullName = "particle-ai/particle-1:free",
            prompt = "Translate.",
            inputText = "Hello",
        )
        assertEquals(
            "particle-ai/particle-1:free",
            payload.getString("model"),
        )
        assertEquals(
            "none",
            payload.getJSONObject("reasoning").getString("effort"),
        )
        assertFalse(payload.has("reasoning_effort"))
    }

    @Test
    fun nvidiaTextUsesDeterministicSampling() {
        val payload = json.parseToJsonElement(
            client.debugBuildRequestBody(
                modelId = "nvidia-nemotron-3-5-lightning-text",
                prompt = "Summarize.",
                inputText = "Hello",
            ),
        ).jsonObject
        assertEquals(0.0, payload.getValue("temperature").jsonPrimitive.content.toDouble(), 0.0)
    }

    @Test
    fun gtxTargetLanguageComesFromLanguage1Fixture() {
        val case = fixtureCases().single { it.name == "gtx_uses_language1_target_language" }
        val block = ProcessingBlock(
            id = "gtx",
            blockType = BlockType.TEXT,
            model = case.modelId,
            prompt = "",
            languageVars = case.languageVars,
        )

        assertEquals(case.targetLanguage, block.gtxTargetLanguage())
    }

    @Test
    fun geminiRequestSelectsStreamingByEndpointNotBody() {
        val payload = json.parseToJsonElement(
            client.debugBuildRequestBody(
                modelId = "google-gemini-3-flash-text",
                prompt = "Summarize this.",
                inputText = "Hello",
                streamingEnabled = false,
            ),
        ).jsonObject
        // The production Gemini body has no "stream" field; the endpoint decides.
        assertFalse(payload.containsKey("stream"))
        assertTrue(geminiTextRequestUrl("m", streamingEnabled = false).endsWith("/m:generateContent"))
        assertTrue(
            geminiTextRequestUrl("m", streamingEnabled = true)
                .endsWith("/m:streamGenerateContent?alt=sse"),
        )
    }

    @Test
    fun debugRequestBodyIsTheProductionPayload() {
        val model = client.resolveModel("google-gemini-3-flash-text")
        assertEquals(
            json.parseToJsonElement(
                buildGeminiPayload(model, "Summarize this.", "Hello", searchEnabled = false).toString(),
            ),
            json.parseToJsonElement(client.debugBuildRequestBody(model.id, "Summarize this.", "Hello")),
        )
        val openAi = client.resolveModel("groq-gpt-oss-120b-text")
        assertEquals(
            json.parseToJsonElement(
                openAiPayload(openAi.provider, openAi.fullName, "Answer.", "Q", stream = false).toString(),
            ),
            json.parseToJsonElement(
                client.debugBuildRequestBody(openAi.id, "Answer.", "Q", streamingEnabled = false),
            ),
        )
    }

    private fun fixtureCases(): List<FixtureCase> {
        val root = json.parseToJsonElement(Files.readAllBytes(fixturePath()).decodeToString()).jsonObject
        return root.getValue("cases").jsonArray.map { element ->
            val case = element.jsonObject
            FixtureCase(
                name = case.getValue("name").jsonPrimitive.content,
                modelId = case.getValue("model_id").jsonPrimitive.content,
                provider = case.getValue("provider").jsonPrimitive.content,
                apiModel = case.getValue("api_model").jsonPrimitive.content,
                supportsSearch = case.getValue("supports_search").jsonPrimitive.boolean,
                thinkingLevel = case["thinking_level"]?.jsonPrimitive?.contentOrNull,
                thinkingIncludeThoughts = case["thinking_include_thoughts"]?.jsonPrimitive?.booleanOrNull,
                thinkingBudget = case["thinking_budget"]
                    ?.jsonPrimitive
                    ?.contentOrNull
                    ?.toIntOrNull(),
                languageVars = case["language_vars"]
                    ?.jsonObject
                    ?.mapValues { (_, value) -> value.jsonPrimitive.content }
                    .orEmpty(),
                targetLanguage = case["target_language"]?.jsonPrimitive?.contentOrNull,
            )
        }
    }

    private fun fixturePath(): Path {
        val candidates = listOf(
            Paths.get("..", "parity-fixtures", "preset-system", "text-provider-routing.json"),
            Paths.get("..", "..", "parity-fixtures", "preset-system", "text-provider-routing.json"),
            Paths.get("parity-fixtures", "preset-system", "text-provider-routing.json"),
        )
        return candidates.firstOrNull(Files::exists)
            ?: error("Could not locate text-provider-routing parity fixture.")
    }

    private fun modelPresentationFixturePath(): Path {
        val candidates = listOf(
            Paths.get("..", "parity-fixtures", "model-catalog", "presentation.json"),
            Paths.get("..", "..", "parity-fixtures", "model-catalog", "presentation.json"),
            Paths.get("parity-fixtures", "model-catalog", "presentation.json"),
        )
        return candidates.firstOrNull(Files::exists)
            ?: error("Could not locate model-catalog presentation parity fixture.")
    }

    private data class FixtureCase(
        val name: String,
        val modelId: String,
        val provider: String,
        val apiModel: String,
        val supportsSearch: Boolean,
        val thinkingLevel: String?,
        val thinkingIncludeThoughts: Boolean?,
        val thinkingBudget: Int?,
        val languageVars: Map<String, String>,
        val targetLanguage: String?,
    )
}
