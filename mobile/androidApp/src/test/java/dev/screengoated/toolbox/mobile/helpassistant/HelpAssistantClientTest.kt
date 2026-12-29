package dev.screengoated.toolbox.mobile.helpassistant

import dev.screengoated.toolbox.mobile.preset.PresetModelCatalog
import dev.screengoated.toolbox.mobile.shared.live.GeneratedLiveModelCatalog
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.json.JSONObject
import java.io.InterruptedIOException
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths
import java.util.Base64
import java.util.concurrent.TimeUnit

class HelpAssistantClientTest {
    @get:Rule val temporary = TemporaryFolder()
    private val json = Json { ignoreUnknownKeys = true }

    @Test
    fun constantsMatchAndroidHelpIndexContract() {
        val cache = fixtureCase("help_index_context")
        assertEquals(1L, cache.getValue("compressed_cache_slots").jsonPrimitive.long)
        assertEquals(HelpIndexCache.MAX_MANIFEST.toLong(), cache.getValue("cache_manifest_max_bytes").jsonPrimitive.long)
        assertTrue(!cache.getValue("persist_expanded").jsonPrimitive.boolean)
        assertEquals("google-gemini-3-5-flash-lite-vision", PRIMARY_MODEL)
        assertEquals("google-gemini-3-6-flash-vision", FALLBACK_MODEL)
        assertEquals(4096, MAX_OUTPUT_TOKENS)
        val contract = parseDelivery(Files.readAllBytes(deliveryContractPath()))
        assertTrue(contract.asset.contains(contract.sha256.take(16)))
        assertTrue(contract.downloadUrl.contains("/sgt-runtime-bundles/"))
    }

    @Test
    fun promptPreservesAndroidHelpAssistantContract() {
        assertTrue(HelpAssistantClient.SYSTEM_PROMPT.contains("Android app help assistant"))
        assertTrue(HelpAssistantClient.SYSTEM_PROMPT.contains("no made up information"))
        assertTrue(HelpAssistantClient.SYSTEM_PROMPT.contains("Do not mention \"Based on the source code\""))
        assertTrue(HelpAssistantClient.SYSTEM_PROMPT.contains("Markdown"))
    }

    @Test
    fun sourceIndexFiltersPlatformAndRanksSignedVectors() {
        val header = JSONObject()
            .put("schemaVersion", 2)
            .put("dimensions", HELP_SOURCE_DIMENSIONS)
            .put("embeddingModel", GeneratedLiveModelCatalog.GEMINI_EMBEDDING_API_MODEL)
            .put("sourceRevision", "a".repeat(40))
        fun source(path: String, platform: String, sign: Byte): String = JSONObject()
            .put("path", path)
            .put("text", "feature")
            .put("startLine", 7)
            .put("platforms", listOf(platform))
            .put("vector", Base64.getEncoder().encodeToString(ByteArray(HELP_SOURCE_DIMENSIONS) { sign }))
            .toString()
        val data = listOf(
            header.toString(),
            source("opposite.kt", "android", -1),
            source("feature.kt", "android", 1),
            source("windows.rs", "windows", 1),
        ).joinToString("\n").encodeToByteArray()
        val entries = parseHelpSourceIndex(data, "android", 3)
        assertEquals(2, entries.size)
        val ranked = rankHelpSourceChunks(entries, DoubleArray(HELP_SOURCE_DIMENSIONS) { 1.0 })
        assertEquals("feature.kt", ranked.first().path)
        assertEquals(7, ranked.first().line)
        assertTrue(runCatching { parseHelpSourceIndex(data, "android", 2) }.isFailure)
    }

    @Test
    fun generatedSourcePackageVerifiesAndLoads() {
        val supplied = System.getenv("SGT_HELP_TEST_MANIFEST")
        assumeTrue(!supplied.isNullOrBlank())
        val manifest = Path.of(requireNotNull(supplied))
        val raw = Files.readAllBytes(manifest)
        val delivery = parseDelivery(raw)
        assertTrue(delivery.sourceIndex)
        val directory = temporary.newFolder()
        val cache = HelpIndexCache(directory)
        val count = cache.load(raw) { Files.readAllBytes(manifest.resolveSibling(it.asset)) }.size
        assertTrue(count > 128)
        assertEquals(count, cache.load(raw) { throw AssertionError("offline") }.size)
        assertEquals(1, requireNotNull(directory.listFiles()).size)
    }

    @Test
    fun sharedFixtureMatchesHelpAssistantBehavior() {
        val cases = json.parseToJsonElement(Files.readAllBytes(fixturePath()).decodeToString())
            .jsonObject
            .getValue("cases")
            .jsonArray
            .associate { element ->
                val case = element.jsonObject
                case.getValue("name").jsonPrimitive.content to case
            }

        val index = cases.getValue("help_index_context")
        assertEquals(HELP_ASSISTANT_TOP_K, index.getValue("top_k").jsonPrimitive.content.toInt())
        assertTrue(index.getValue("empty_terms_use_first_chunks").jsonPrimitive.boolean)
        assertEquals(listOf("path", "text"), index.getValue("score_inputs").jsonArray.map { it.jsonPrimitive.content })
        assertEquals(3.0, index.getValue("path_match_boost").jsonPrimitive.double, 0.0)

        val modelChain = cases.getValue("model_chain")
        assertEquals(PRIMARY_MODEL, modelChain.getValue("primary").jsonPrimitive.content)
        assertEquals(FALLBACK_MODEL, modelChain.getValue("fallback").jsonPrimitive.content)
        assertEquals(MAX_OUTPUT_TOKENS, modelChain.getValue("max_output_tokens").jsonPrimitive.content.toInt())
        assertEquals(LOOKUP_TIMEOUT_MS, modelChain.getValue("lookup_timeout_ms").jsonPrimitive.long)
        assertEquals(PRIMARY_TIMEOUT_MS, modelChain.getValue("primary_timeout_ms").jsonPrimitive.long)
        assertEquals(FALLBACK_TIMEOUT_MS, modelChain.getValue("fallback_timeout_ms").jsonPrimitive.long)
        assertEquals(0.7, modelChain.getValue("temperature").jsonPrimitive.double, 0.0)
        val thinking = modelChain.getValue("thinking_config").jsonObject
        for (modelId in listOf(PRIMARY_MODEL, FALLBACK_MODEL)) {
            val apiModel = requireNotNull(PresetModelCatalog.getById(modelId))
            assertEquals(
                thinking.getValue(modelId).jsonObject
                    .mapValues { it.value.jsonPrimitive.content },
                PresetModelCatalog.geminiImportantTaskThinkingConfig(
                    apiModel.provider,
                    apiModel.fullName,
                )
                    ?.mapValues { it.value.toString() },
            )
        }

        val prompt = cases.getValue("prompt_contract")
        assertTrue(prompt.getValue("question_language_answer").jsonPrimitive.boolean)
        assertTrue(prompt.getValue("markdown_output").jsonPrimitive.boolean)
        assertTrue(prompt.getValue("forbid_made_up_information").jsonPrimitive.boolean)
        assertTrue(prompt.getValue("forbid_source_code_framing").jsonPrimitive.boolean)

        val overlayRecovery = cases.getValue("android_overlay_permission_recovery")
        assertEquals(
            "launch_system_overlay_settings",
            overlayRecovery.getValue("missing_overlay_permission").jsonPrimitive.content,
        )
        assertTrue(overlayRecovery.getValue("pending_question_preserved").jsonPrimitive.boolean)
        assertTrue(overlayRecovery.getValue("retry_overlay_after_permission_granted").jsonPrimitive.boolean)
        assertEquals("none", overlayRecovery.getValue("fallback_answer_surface").jsonPrimitive.content)
    }

    @Test
    fun searchRankingUsesWindowsNonOverlappingMatchCount() {
        assertRankingCase("search_ranking_uses_non_overlapping_matches")
    }

    @Test
    fun koreanQuestion_keepsHangulTerms() {
        assertRankingCase("search_terms_keep_hangul_letters")
    }

    @Test
    fun accentedQuestion_keepsWholeTerms() {
        assertRankingCase("search_terms_keep_accented_letters")
        assertEquals(listOf("làm", "sao", "đổi", "giọng", "đọc"), helpAssistantSearchTerms("Làm sao đổi giọng đọc?"))
    }

    private fun assertRankingCase(name: String) {
        val case = fixtureCase(name)
        val chunksById = case.getValue("chunks").jsonArray.map { element ->
            val chunk = element.jsonObject
            chunk.getValue("id").jsonPrimitive.content to ChunkEntry(
                path = chunk.getValue("path").jsonPrimitive.content,
                text = chunk.getValue("text").jsonPrimitive.content,
            )
        }
        val ranked = rankHelpAssistantChunks(
            index = chunksById.map { it.second },
            question = case.getValue("question").jsonPrimitive.content,
        )
        val idsByChunk = chunksById.associate { (id, chunk) -> chunk to id }
        val expected = case.getValue("expected_top_ids").jsonArray.map { it.jsonPrimitive.content }

        assertEquals(expected, ranked.map { idsByChunk.getValue(it) })
    }

    @Test
    fun helpDataFiltersEntriesToAndroidAndSharedScopes() {
        val bytes = """{"schemaVersion":1,"entries":[
            {"path":"shared","text":"one","platforms":["windows","android"]},
            {"path":"windows","text":"two","platforms":["windows"]}
        ]}""".trimIndent().encodeToByteArray()

        assertEquals(listOf("shared"), parseHelpIndex(bytes, "android").map(ChunkEntry::path))
    }

    @Test
    fun localizedPlaceholderAndLoadingTextUseAndroidScopedCopy() {
        val locale = MobileLocaleText.forLanguage("en")

        assertEquals(locale.helpAssistantRestPlaceholder, helpPlaceholder(locale))
        assertEquals(locale.helpAssistantRestLoading, helpLoadingMessage(locale))
    }

    @Test
    fun resultMarkdownUsesQuestionAndAnswer() {
        val markdown = helpResultMarkdown(
            question = "How do I use the bubble?",
            answer = "Tap it.",
        )

        assertTrue(markdown.startsWith("### How do I use the bubble?"))
        assertTrue(markdown.endsWith("Tap it."))
    }

    @Test
    fun errorMarkdownIsUserVisible() {
        val markdown = helpErrorMarkdown("Missing key")

        assertTrue(markdown.contains("## ❌ Error"))
        assertTrue(markdown.contains("Missing key"))
    }

    @Test
    fun missingKeyUsesSharedApiKeyNoticeMarker() = runTest {
        val result = HelpAssistantClient(OkHttpClient()) { error("Help data must not be requested") }.ask(
            HelpAssistantRequest(
                question = "How do I use it?",
                uiLanguage = "en",
                geminiApiKey = "",
            ),
        )

        assertTrue(result.isFailure)
        assertEquals("NO_API_KEY:gemini", result.exceptionOrNull()?.message)
    }

    @Test
    fun silentPrimaryModelHandsTheQuestionToTheFallback() = runTest {
        val limits = mutableListOf<Pair<String, Long>>()
        val provider = Interceptor { chain ->
            val model = chain.request().url.pathSegments.last().substringBefore(':')
            limits += model to TimeUnit.NANOSECONDS.toMillis(chain.call().timeout().timeoutNanos())
            if (limits.size == 1) throw InterruptedIOException("timeout")
            Response.Builder()
                .request(chain.request())
                .protocol(Protocol.HTTP_1_1)
                .code(200)
                .message("OK")
                .body("""{"candidates":[{"content":{"parts":[{"text":"Tap it."}]}}]}""".toResponseBody())
                .build()
        }
        val client = HelpAssistantClient(OkHttpClient.Builder().addInterceptor(provider).build()) {
            listOf(ChunkEntry(path = "bubble", text = "Tap the bubble."))
        }

        val answer = client.ask(HelpAssistantRequest("How do I use the bubble?", "en", "test-key"))

        assertEquals("Tap it.", answer.getOrThrow())
        val primary = requireNotNull(PresetModelCatalog.getById(PRIMARY_MODEL)).fullName
        val fallback = requireNotNull(PresetModelCatalog.getById(FALLBACK_MODEL)).fullName
        assertEquals(listOf(primary to PRIMARY_TIMEOUT_MS, fallback to FALLBACK_TIMEOUT_MS), limits)
    }

    private fun fixturePath(): Path {
        val candidates = listOf(
            Paths.get("..", "parity-fixtures", "mobile-shell", "help-assistant.json"),
            Paths.get("..", "..", "parity-fixtures", "mobile-shell", "help-assistant.json"),
            Paths.get("parity-fixtures", "mobile-shell", "help-assistant.json"),
        )
        return candidates.firstOrNull { Files.exists(it) }
            ?: error("Missing help assistant fixture. Tried: $candidates")
    }

    private fun deliveryContractPath(): Path {
        val candidates = listOf(
            Paths.get("..", "component-delivery", "help-index-v1.json"),
            Paths.get("..", "..", "component-delivery", "help-index-v1.json"),
            Paths.get("component-delivery", "help-index-v1.json"),
        )
        return candidates.firstOrNull { Files.exists(it) }
            ?: error("Missing help delivery contract. Tried: $candidates")
    }

    private fun fixtureCase(name: String) = json
        .parseToJsonElement(Files.readAllBytes(fixturePath()).decodeToString())
        .jsonObject
        .getValue("cases")
        .jsonArray
        .first { it.jsonObject.getValue("name").jsonPrimitive.content == name }
        .jsonObject
}
