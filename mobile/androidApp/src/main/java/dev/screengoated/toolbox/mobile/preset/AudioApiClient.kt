package dev.screengoated.toolbox.mobile.preset

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import java.io.IOException

internal data class AudioStreamingTranscriptResult(
    val transcript: String,
    val producedRealtimePaste: Boolean = false,
    /** The stream failed before the stop; its cause was already shown and [transcript] is what it committed. */
    val endedEarly: Boolean = false,
)

internal interface AudioStreamingSession {
    suspend fun appendPcm16Chunk(chunk: ShortArray)

    suspend fun finish(): AudioStreamingTranscriptResult

    fun cancel()
}

class AudioApiClient(
    internal val appContext: Context,
    internal val httpClient: OkHttpClient,
) {
    internal suspend fun openStreamingSession(
        modelId: String,
        _prompt: String,
        apiKeys: ApiKeys,
        uiLanguage: String,
        onChunk: (String) -> Unit,
        onInterim: (String) -> Unit = {},
        onStreamFailed: (Throwable) -> Unit = {},
    ): AudioStreamingSession? {
        val model = resolveModel(modelId)
        require(model.modelType == PresetModelType.AUDIO && model.provider.hasAudioPresetRuntime()) {
            "Unsupported audio provider: ${model.provider.name.lowercase()}"
        }
        return when (model.provider) {
            PresetModelProvider.GEMINI_LIVE -> openGeminiLiveDictation(
                model = model,
                apiKey = apiKeys.geminiKey,
                onChunk = onChunk,
                onInterim = onInterim,
                onStreamFailed = onStreamFailed,
            )

            else -> null
        }
    }

    suspend fun executeStreaming(
        modelId: String,
        prompt: String,
        wavBytes: ByteArray,
        apiKeys: ApiKeys,
        uiLanguage: String,
        onChunk: (String) -> Unit,
        streamingEnabled: Boolean = true,
        inputLanguage: String? = null,
    ): Result<String> = withContext(Dispatchers.IO) {
        runCatching {
            val model = resolveModel(modelId)
            require(model.modelType == PresetModelType.AUDIO && model.provider.hasAudioPresetRuntime()) {
                "Unsupported audio provider: ${model.provider.name.lowercase()}"
            }
            val text = try {
                transcribe(model, prompt, wavBytes, apiKeys, onChunk, streamingEnabled, inputLanguage)
            } catch (_: GeminiNoOutput) {
                ""
            }
            text.ifBlank { throw PresetNoSpeech() }
        }
    }

    private suspend fun transcribe(
        model: PresetModelDescriptor,
        prompt: String,
        wavBytes: ByteArray,
        apiKeys: ApiKeys,
        onChunk: (String) -> Unit,
        streamingEnabled: Boolean,
        inputLanguage: String?,
    ): String = when (model.provider) {
        PresetModelProvider.GROQ -> transcribeWithGroq(
            model = model,
            wavBytes = wavBytes,
            apiKey = apiKeys.groqKey,
            inputLanguage = inputLanguage,
        )

        PresetModelProvider.GOOGLE -> transcribeWithGemini(
            model = model,
            prompt = prompt,
            wavBytes = wavBytes,
            apiKey = apiKeys.geminiKey,
            onChunk = onChunk,
            streamingEnabled = streamingEnabled,
        )

        PresetModelProvider.GEMINI_LIVE -> transcribeWithGeminiLiveInput(
            model = model,
            wavBytes = wavBytes,
            apiKey = apiKeys.geminiKey,
            onChunk = onChunk,
        )

        else -> throw IOException("Unsupported audio provider: ${model.provider.name.lowercase()}")
    }

    internal fun resolveModel(modelId: String): PresetModelDescriptor {
        return requireNotNull(PresetModelCatalog.getById(modelId)) {
            "Unknown model config: $modelId"
        }
    }
}
