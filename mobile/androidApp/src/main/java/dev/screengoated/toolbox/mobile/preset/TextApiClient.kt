package dev.screengoated.toolbox.mobile.preset

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import java.io.IOException

data class ApiKeys(
    val geminiKey: String = "",
    val groqKey: String = "",
    val openRouterKey: String = "",
    val nvidiaKey: String = "",
    val ollamaBaseUrl: String = "",
)

class TextApiClient(internal val httpClient: OkHttpClient) {

    suspend fun executeStreaming(
        modelId: String,
        prompt: String,
        inputText: String,
        apiKeys: ApiKeys,
        uiLanguage: String,
        searchLabel: String?,
        onChunk: (String) -> Unit,
        streamingEnabled: Boolean = true,
        searchEnabled: Boolean = false,
        targetLanguage: String? = null,
        expectsJson: Boolean = false,
    ): Result<String> = withContext(Dispatchers.IO) {
        runCatching {
            val model = resolveModel(modelId)
            requireExplicitSearchOptIn(model, searchEnabled)
            require(model.modelType == PresetModelType.TEXT && model.provider.hasTextPresetRuntime()) {
                "Unsupported text provider: ${model.provider.name.lowercase()}"
            }
            require(!searchEnabled || PresetModelCatalog.supportsTextSearch(model)) {
                "SEARCH_UNSUPPORTED:${model.provider.name.lowercase()}:${model.fullName}"
            }
            val textPrompt = PresetTextPrompt(prompt, inputText, expectsJson)
            val normalizer = InitialLineBreakNormalizer()
            val normalizedOnChunk: (String) -> Unit = { chunk ->
                normalizer.observe(textPrompt.observe(chunk))?.let(onChunk)
            }
            val result = when (model.provider) {
                PresetModelProvider.GOOGLE -> streamGemini(
                    model = model,
                    prompt = prompt,
                    inputText = textPrompt.markedText,
                    apiKey = apiKeys.geminiKey,
                    uiLanguage = uiLanguage,
                    onChunk = normalizedOnChunk,
                    streamingEnabled = streamingEnabled,
                    searchEnabled = searchEnabled,
                )

                PresetModelProvider.GROQ -> {
                    if (isGroqCompound(model.fullName)) {
                        runGroqCompound(
                            apiKey = apiKeys.groqKey,
                            model = model,
                            prompt = prompt,
                            inputText = textPrompt.markedText,
                            searchLabel = searchLabel,
                            onChunk = normalizedOnChunk,
                        )
                    } else {
                        streamOpenAiCompatible(
                            endpoint = GROQ_ENDPOINT,
                            apiKey = apiKeys.groqKey,
                            providerName = "Groq",
                            model = model,
                            prompt = prompt,
                            inputText = textPrompt.markedText,
                            uiLanguage = uiLanguage,
                            onChunk = normalizedOnChunk,
                            streamingEnabled = streamingEnabled,
                            searchEnabled = searchEnabled,
                        )
                    }
                }

                PresetModelProvider.OPENROUTER -> streamOpenAiCompatible(
                    endpoint = OPENROUTER_ENDPOINT,
                    apiKey = apiKeys.openRouterKey,
                    providerName = "OpenRouter",
                    model = model,
                    prompt = prompt,
                    inputText = textPrompt.markedText,
                    uiLanguage = uiLanguage,
                    onChunk = normalizedOnChunk,
                    streamingEnabled = streamingEnabled,
                )

                PresetModelProvider.NVIDIA -> streamOpenAiCompatible(
                    endpoint = NVIDIA_ENDPOINT,
                    apiKey = apiKeys.nvidiaKey,
                    providerName = "NVIDIA",
                    model = model,
                    prompt = prompt,
                    inputText = textPrompt.markedText,
                    uiLanguage = uiLanguage,
                    onChunk = normalizedOnChunk,
                    streamingEnabled = streamingEnabled,
                )

                PresetModelProvider.GOOGLE_GTX -> translateGoogleGtx(
                    inputText = inputText,
                    prompt = prompt,
                    targetLanguage = targetLanguage,
                    onChunk = normalizedOnChunk,
                )

                PresetModelProvider.OLLAMA -> streamOllama(
                    baseUrl = apiKeys.ollamaBaseUrl,
                    model = model,
                    prompt = prompt,
                    inputText = textPrompt.markedText,
                    uiLanguage = uiLanguage,
                    onChunk = normalizedOnChunk,
                    streamingEnabled = streamingEnabled,
                )

                PresetModelProvider.TAALAS -> translateTaalas(
                    inputText = textPrompt.markedText,
                    prompt = prompt,
                    onChunk = normalizedOnChunk,
                )

                PresetModelProvider.GEMINI_LIVE -> httpClient.streamGeminiLiveText(
                    model = model,
                    apiKey = apiKeys.geminiKey,
                    prompt = prompt,
                    inputText = textPrompt.markedText,
                    onChunk = normalizedOnChunk,
                )

                else ->
                    throw IOException("Unsupported text provider: ${model.provider.name.lowercase()}")
            }
            normalizer.finish(textPrompt.finish(result))
        }
    }

    fun debugResolveTextRequest(modelId: String): ResolvedTextRequest {
        val model = resolveModel(modelId)
        return ResolvedTextRequest(
            modelId = model.id,
            provider = model.provider,
            apiModel = model.fullName,
            supportsSearch = PresetModelCatalog.supportsTextSearch(model),
            geminiThinkingConfig = PresetModelCatalog.geminiThinkingConfig(
                model.provider,
                model.fullName,
            ),
        )
    }

    fun debugBuildRequestBody(
        modelId: String,
        prompt: String,
        inputText: String,
        streamingEnabled: Boolean = true,
        searchEnabled: Boolean = false,
    ): String {
        val model = resolveModel(modelId)
        requireExplicitSearchOptIn(model, searchEnabled)
        require(!searchEnabled || PresetModelCatalog.supportsTextSearch(model)) {
            "SEARCH_UNSUPPORTED:${model.provider.name.lowercase()}:${model.fullName}"
        }
        val payload = when (model.provider) {
            PresetModelProvider.GOOGLE -> buildGeminiPayload(model, prompt, inputText, searchEnabled)

            PresetModelProvider.GROQ -> if (isGroqCompound(model.fullName)) {
                groqCompoundPayload(model.fullName, prompt, inputText)
            } else {
                openAiPayload(
                    model.provider, model.fullName, prompt, inputText,
                    stream = streamingEnabled, searchEnabled = searchEnabled,
                )
            }

            else -> openAiPayload(
                model.provider, model.fullName, prompt, inputText,
                stream = streamingEnabled,
            )
        }
        return payload.toString()
    }

    internal fun resolveModel(modelId: String): PresetModelDescriptor {
        return requireNotNull(PresetModelCatalog.getById(modelId)) {
            "Unknown model config: $modelId"
        }
    }

    internal fun thinkingLabel(uiLanguage: String): String = when (uiLanguage) {
        "vi" -> "AI đang suy nghĩ..."
        "ko" -> "AI가 생각하는 중..."
        else -> "AI is thinking..."
    }

    companion object {
        const val WIPE_SIGNAL: String = "\u0000WIPE\u0000"
    }
}

data class ResolvedTextRequest(
    val modelId: String,
    val provider: PresetModelProvider,
    val apiModel: String,
    val supportsSearch: Boolean,
    val geminiThinkingConfig: Map<String, Any>?,
)
