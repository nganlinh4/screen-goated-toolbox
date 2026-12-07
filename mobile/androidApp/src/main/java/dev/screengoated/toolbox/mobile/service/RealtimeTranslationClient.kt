package dev.screengoated.toolbox.mobile.service

import android.util.Log
import dev.screengoated.toolbox.mobile.model.LanguageCatalog
import dev.screengoated.toolbox.mobile.preset.ApiKeys
import dev.screengoated.toolbox.mobile.preset.ModelUsageStats
import dev.screengoated.toolbox.mobile.preset.NVIDIA_ENDPOINT
import dev.screengoated.toolbox.mobile.preset.PresetModelCatalog
import dev.screengoated.toolbox.mobile.preset.PresetModelDescriptor
import dev.screengoated.toolbox.mobile.preset.PresetModelProvider
import dev.screengoated.toolbox.mobile.preset.PresetRuntimeSettings
import dev.screengoated.toolbox.mobile.preset.applyFastReasoningPolicy
import dev.screengoated.toolbox.mobile.preset.claimPresetModelAttempt
import dev.screengoated.toolbox.mobile.preset.PresetModelAttempt
import dev.screengoated.toolbox.mobile.preset.newPresetCall
import dev.screengoated.toolbox.mobile.preset.preflightSkipReason
import dev.screengoated.toolbox.mobile.preset.providerFailureMessage
import dev.screengoated.toolbox.mobile.preset.providerKey
import dev.screengoated.toolbox.mobile.preset.recordPresetModelFailure
import dev.screengoated.toolbox.mobile.preset.recordPresetModelSuccess
import dev.screengoated.toolbox.mobile.preset.releasePresetModelProbe
import dev.screengoated.toolbox.mobile.preset.shouldBlockRetryProvider
import dev.screengoated.toolbox.mobile.preset.streamGeminiLiveText
import dev.screengoated.toolbox.mobile.shared.failure.UserFailure
import dev.screengoated.toolbox.mobile.shared.failure.mostActionable
import dev.screengoated.toolbox.mobile.shared.live.LiveTranslationModelCatalog
import dev.screengoated.toolbox.mobile.shared.live.TranslationRequest
import dev.screengoated.toolbox.mobile.shared.live.TranslationResponse
import dev.screengoated.toolbox.mobile.shared.live.TranslationPatch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.util.concurrent.LinkedBlockingDeque
import java.util.concurrent.TimeUnit

class RealtimeTranslationClient(
    private val httpClient: OkHttpClient,
) {
    suspend fun translate(
        geminiApiKey: String,
        groqApiKey: String,
        nvidiaApiKey: String,
        request: TranslationRequest,
        targetLanguage: String,
        providerId: String,
        llmChain: List<String>,
        runtimeSettings: PresetRuntimeSettings,
        isCurrent: () -> Boolean = { true },
    ): TranslationExecutionResult = withContext(Dispatchers.IO) {
        val primaryId = providerId
        withTranslationFallback(isCurrent, primary = {
            translateWithExactProvider(
                geminiApiKey = geminiApiKey,
                groqApiKey = groqApiKey,
                nvidiaApiKey = nvidiaApiKey,
                request = request,
                targetLanguage = targetLanguage,
                providerId = primaryId,
                llmChain = llmChain,
                runtimeSettings = runtimeSettings,
                isCurrent = isCurrent,
            )
        }, fallback = {
            val fallbackId = if (primaryId == PROVIDER_GTX) PROVIDER_LLM else PROVIDER_GTX
            translateWithExactProvider(
            geminiApiKey = geminiApiKey,
            groqApiKey = groqApiKey,
            nvidiaApiKey = nvidiaApiKey,
            request = request,
            targetLanguage = targetLanguage,
            providerId = fallbackId,
            llmChain = llmChain,
            runtimeSettings = runtimeSettings,
            isCurrent = isCurrent,
        )
        })
    }

    suspend fun translateWithExactProvider(
        geminiApiKey: String,
        groqApiKey: String,
        nvidiaApiKey: String,
        request: TranslationRequest,
        targetLanguage: String,
        providerId: String,
        llmChain: List<String>,
        runtimeSettings: PresetRuntimeSettings,
        isCurrent: () -> Boolean = { true },
    ): TranslationExecutionResult = withContext(Dispatchers.IO) {
        ensureTranslationRequestCurrent(isCurrent)
        val apiKeys = ApiKeys(
            geminiKey = geminiApiKey,
            groqKey = groqApiKey,
            nvidiaKey = nvidiaApiKey,
        )
        val response = dispatchProvider(
            providerId = providerId,
            apiKeys = apiKeys,
            request = request,
            targetLanguage = targetLanguage,
            llmChain = llmChain,
            runtimeSettings = runtimeSettings,
            isCurrent = isCurrent,
        )
        TranslationExecutionResult(providerId, response)
    }

    private suspend fun dispatchProvider(
        providerId: String,
        apiKeys: ApiKeys,
        request: TranslationRequest,
        targetLanguage: String,
        llmChain: List<String>,
        runtimeSettings: PresetRuntimeSettings,
        isCurrent: () -> Boolean,
    ): TranslationResponse {
        Log.d(
            TRANSLATION_TAG,
            "request provider=$providerId range=${request.sourceStart}-${request.sourceEnd} finalize=${request.bytesToCommit} draft=${request.draftSource.length}",
        )
        if (providerId == PROVIDER_GTX) {
            return translateWithGoogleGtx(request, targetLanguage)
        }
        return translateWithLlmChain(
            chainModelIds = llmChain,
            apiKeys = apiKeys,
            runtimeSettings = runtimeSettings,
            request = request,
            targetLanguage = targetLanguage,
            isCurrent = isCurrent,
        )
    }

    private suspend fun translateWithLlmChain(
        chainModelIds: List<String>,
        apiKeys: ApiKeys,
        runtimeSettings: PresetRuntimeSettings,
        request: TranslationRequest,
        targetLanguage: String,
        isCurrent: () -> Boolean,
    ): TranslationResponse {
        var lastError: Throwable? = null
        val failures = mutableListOf<UserFailure>()
        val blockedProviders = mutableSetOf<PresetModelProvider>()
        for (modelId in chainModelIds) {
            ensureTranslationRequestCurrent(isCurrent)
            val descriptor = PresetModelCatalog.getById(modelId) ?: continue
            if (descriptor.provider !in TEXT_LLM_PROVIDERS) {
                continue
            }
            val modelAttempt = PresetModelAttempt(descriptor.id)
            val skip = preflightSkipReason(
                modelId = descriptor.id,
                provider = descriptor.provider,
                apiKeys = apiKeys,
                blockedProviders = blockedProviders,
                settings = runtimeSettings,
            ) ?: claimPresetModelAttempt(modelAttempt)
            if (skip != null) continue
            val result = try {
                when (descriptor.provider) {
                    PresetModelProvider.GOOGLE -> {
                        val key = apiKeys.geminiKey.takeIf { it.isNotBlank() }
                            ?: throw IOException("NO_API_KEY:google")
                        translateWithGemini(
                            descriptor = descriptor,
                            apiKey = key,
                            request = request,
                            targetLanguage = targetLanguage,
                        )
                    }

                    PresetModelProvider.GEMINI_LIVE -> {
                        val key = apiKeys.geminiKey.takeIf { it.isNotBlank() }
                            ?: throw IOException("NO_API_KEY:gemini-live")
                        translateWithGeminiLive(
                            descriptor = descriptor,
                            apiKey = key,
                            request = request,
                            targetLanguage = targetLanguage,
                        )
                    }

                    PresetModelProvider.GROQ -> {
                        val key = apiKeys.groqKey.takeIf { it.isNotBlank() }
                            ?: throw IOException("NO_API_KEY:groq")
                        translateWithGroq(
                            descriptor = descriptor,
                            apiKey = key,
                            request = request,
                            targetLanguage = targetLanguage,
                        )
                    }

                    PresetModelProvider.NVIDIA -> {
                        val key = apiKeys.nvidiaKey.takeIf { it.isNotBlank() }
                            ?: throw IOException("NO_API_KEY:nvidia")
                        translateWithNvidia(
                            descriptor = descriptor,
                            apiKey = key,
                            request = request,
                            targetLanguage = targetLanguage,
                        )
                    }

                    else -> null
                }
            } catch (cancelled: CancellationException) {
                releasePresetModelProbe(modelAttempt)
                throw cancelled
            } catch (error: Throwable) {
                val message = error.message ?: error.toString()
                recordPresetModelFailure(modelAttempt, message)
                if (shouldBlockRetryProvider(message)) blockedProviders += descriptor.provider
                failures += UserFailure.fromThrowable(error).at(providerKey(descriptor.provider), descriptor.displayName)
                lastError = error
                null
            }
            if (result != null) {
                recordPresetModelSuccess(modelAttempt)
                return result
            }
            releasePresetModelProbe(modelAttempt)
        }
        val chainError = lastError ?: throw IOException("No LLM provider in the priority chain produced a translation.")
        throw TranslationProvidersFailed(mostActionable(failures) ?: UserFailure.fromThrowable(chainError), chainError)
    }

    private suspend fun translateWithGeminiLive(
        descriptor: PresetModelDescriptor,
        apiKey: String,
        request: TranslationRequest,
        targetLanguage: String,
    ): TranslationResponse {
        val text = httpClient.streamGeminiLiveText(
            model = descriptor,
            apiKey = apiKey,
            prompt = "",
            inputText = buildStructuredPrompt(request, targetLanguage),
            onChunk = {},
        )
        return parseTranslationResponse(text, request)
    }

    private fun translateWithGroq(
        descriptor: PresetModelDescriptor,
        apiKey: String,
        request: TranslationRequest,
        targetLanguage: String,
    ): TranslationResponse {
        val requestBody = applyFastReasoningPolicy(
            JSONObject()
                .put("model", descriptor.fullName)
                .put("messages", liveTranslateMessages(request, targetLanguage))
                .put("stream", false)
            .put("max_tokens", 512)
            .put("response_format", JSONObject().put("type", "json_object")),
            PresetModelProvider.GROQ,
            descriptor.fullName,
        )
            .toString()
            .toRequestBody(JSON_MEDIA_TYPE)

        val httpRequest = Request.Builder()
            .url("https://api.groq.com/openai/v1/chat/completions")
            .header("Authorization", "Bearer $apiKey")
            .header("Content-Type", "application/json")
            .post(requestBody)
            .build()

        httpClient.newPresetCall(httpRequest, descriptor, streamingEnabled = false).execute().use { response ->
            ModelUsageStats.update(PresetModelProvider.GROQ, descriptor.fullName, response.headers)
            if (!response.isSuccessful) {
                throw IOException(response.providerFailureMessage("Groq translation request"))
            }
            val body = response.body.string().orEmpty()
            val root = JSONObject(body)
            val jsonText = root.optJSONArray("choices")
                ?.optJSONObject(0)
                ?.optJSONObject("message")
                ?.optString("content")
                .orEmpty()
            return parseTranslationResponse(jsonText, request)
        }
    }

    private fun translateWithNvidia(
        descriptor: PresetModelDescriptor,
        apiKey: String,
        request: TranslationRequest,
        targetLanguage: String,
    ): TranslationResponse {
        val payload = applyFastReasoningPolicy(
            JSONObject()
                .put("model", descriptor.fullName)
                .put("messages", liveTranslateMessages(request, targetLanguage))
                .put("stream", false)
                .put("max_tokens", 512)
                .put("temperature", 0)
                .put("response_format", liveTranslateResponseFormat()),
            PresetModelProvider.NVIDIA,
            descriptor.fullName,
        )
        val httpRequest = Request.Builder()
            .url(NVIDIA_ENDPOINT)
            .header("Authorization", "Bearer $apiKey")
            .header("Content-Type", "application/json")
            .post(payload.toString().toRequestBody(JSON_MEDIA_TYPE))
            .build()

        httpClient.newPresetCall(httpRequest, descriptor, streamingEnabled = false).execute().use { response ->
            ModelUsageStats.update(PresetModelProvider.NVIDIA, descriptor.fullName, response.headers)
            if (!response.isSuccessful) {
                throw IOException(response.providerFailureMessage("NVIDIA translation request"))
            }
            val content = JSONObject(response.body.string().orEmpty())
                .optJSONArray("choices")
                ?.optJSONObject(0)
                ?.optJSONObject("message")
                ?.optString("content")
                .orEmpty()
            return parseTranslationResponse(content, request)
        }
    }

    private fun translateWithGemini(
        descriptor: PresetModelDescriptor,
        apiKey: String,
        request: TranslationRequest,
        targetLanguage: String,
    ): TranslationResponse {
        val generationConfig = JSONObject().put("responseMimeType", "application/json")
        PresetModelCatalog.geminiThinkingConfig(
            PresetModelProvider.GOOGLE,
            descriptor.fullName,
        )?.let { thinking ->
            generationConfig.put("thinkingConfig", JSONObject(thinking))
        }
        val requestBody = JSONObject()
            .put(
                "contents",
                JSONArray().put(
                    JSONObject()
                        .put("role", "user")
                        .put(
                            "parts",
                            JSONArray().put(
                                JSONObject().put("text", buildStructuredPrompt(request, targetLanguage)),
                            ),
                        ),
                ),
            )
            .put(
                "generationConfig",
                generationConfig,
            )
            .toString()
            .toRequestBody(JSON_MEDIA_TYPE)

        val httpRequest = Request.Builder()
            .url("https://generativelanguage.googleapis.com/v1beta/models/${descriptor.fullName}:generateContent")
            .header("x-goog-api-key", apiKey)
            .header("Content-Type", "application/json")
            .post(requestBody)
            .build()

        httpClient.newPresetCall(httpRequest, descriptor, streamingEnabled = false).execute().use { response ->
            ModelUsageStats.update(PresetModelProvider.GOOGLE, descriptor.fullName, response.headers)
            if (!response.isSuccessful) {
                throw IOException(response.providerFailureMessage("Gemini translation request"))
            }
            val body = response.body.string().orEmpty()
            val root = JSONObject(body)
            val parts = root.optJSONArray("candidates")
                ?.optJSONObject(0)
                ?.optJSONObject("content")
                ?.optJSONArray("parts")
                ?: throw IOException("Gemini translation response body was empty.")
            val jsonText = buildString {
                for (index in 0 until parts.length()) {
                    append(parts.optJSONObject(index)?.optString("text").orEmpty())
                }
            }
            return parseTranslationResponse(jsonText, request)
        }
    }

    private fun translateWithGoogleGtx(
        request: TranslationRequest,
        targetLanguage: String,
    ): TranslationResponse {
        val patches = mutableListOf<TranslationPatch>()
        if (request.finalizedSource.isNotBlank()) {
            val translated = translateWithGoogleGtxText(
                text = request.finalizedSource,
                targetLanguage = targetLanguage,
            ) ?: error("GTX finalized translation failed.")
            patches += TranslationPatch(
                sourceStart = request.sourceStart,
                sourceEnd = request.finalizedSourceEnd,
                state = "final",
                translation = translated,
            )
        }
        if (request.draftSource.isNotBlank()) {
            val translated = translateWithGoogleGtxText(
                text = request.draftSource,
                targetLanguage = targetLanguage,
            ) ?: error("GTX draft translation failed.")
            patches += TranslationPatch(
                sourceStart = request.draftSourceStart,
                sourceEnd = request.sourceEnd,
                state = "draft",
                translation = translated,
            )
        }
        return validateTranslationResponse(TranslationResponse(patches), request)
    }

    private fun translateWithGoogleGtxText(
        text: String,
        targetLanguage: String,
    ): String? {
        val targetCode = LanguageCatalog.codeForName(targetLanguage).lowercase()
        val request = Request.Builder()
            .url(
                "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=$targetCode&dt=t&q=${java.net.URLEncoder.encode(text, "UTF-8")}",
            )
            .header("User-Agent", "Mozilla/5.0")
            .build()
        httpClient.newCall(request).execute().use { response ->
            if (!response.isSuccessful) {
                return null
            }
            val payload = response.body.string().orEmpty()
            val sentences = JSONArray(payload).optJSONArray(0) ?: return null
            return buildString {
                for (index in 0 until sentences.length()) {
                    append(sentences.optJSONArray(index)?.optString(0).orEmpty())
                }
            }.ifBlank { null }
        }
    }

    private companion object {
        private val JSON_MEDIA_TYPE = "application/json; charset=utf-8".toMediaType()
        private val PROVIDER_LLM = LiveTranslationModelCatalog.PROVIDER_LLM
        private val PROVIDER_GTX = LiveTranslationModelCatalog.PROVIDER_GTX
        private const val TRANSLATION_TAG = "LiveTranslate"
        private val TEXT_LLM_PROVIDERS = setOf(
            PresetModelProvider.GOOGLE,
            PresetModelProvider.GEMINI_LIVE,
            PresetModelProvider.GROQ,
            PresetModelProvider.NVIDIA,
        )
    }

    data class TranslationExecutionResult(
        val providerId: String,
        val response: TranslationResponse,
    )
}
