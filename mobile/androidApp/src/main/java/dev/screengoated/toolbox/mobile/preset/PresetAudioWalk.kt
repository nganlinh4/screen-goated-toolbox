package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.service.isGeminiLiveTranslateApiModel
import dev.screengoated.toolbox.mobile.shared.preset.ProcessingBlock
import java.io.IOException

/**
 * A recording in which the model heard nothing to write down. That is the
 * answer, not a failure: another model would only invent words for it.
 */
internal class PresetNoSpeech : IOException("NO_SPEECH: the recording produced no text") {
    fun text(language: String): String = triLang(
        language,
        en = "No speech was heard in the recording.",
        vi = "Không nghe thấy tiếng nói trong bản ghi âm.",
        ko = "녹음에서 말소리가 들리지 않았습니다.",
    )
}

/** What a result window or notice shows for the error that ended a preset step. */
internal fun presetStepMessage(error: Throwable, language: String, feature: String?): String =
    if (error is PresetNoSpeech) error.text(language) else presetUserFailure(error).message(language, feature)

/**
 * The models that do the same job as the chosen one: a transcriber is only
 * replaced by a transcriber, and a model that follows the block's instruction
 * only by another such model. Null when no other model does that job.
 */
internal fun audioRetryOrder(
    chosen: PresetModelDescriptor,
    apiKeys: ApiKeys,
    settings: PresetRuntimeSettings,
): PresetRetryOrder? {
    if (chosen.modelType != PresetModelType.AUDIO || isGeminiLiveTranslateApiModel(chosen.fullName)) return null
    val chain = if (chosen.isNonLlm) {
        GeneratedPresetModelCatalogData.audioTranscriptionModelChain
    } else {
        GeneratedPresetModelCatalogData.audioInstructionModelChain
    }
    return PresetRetryOrder { current, failed, blocked ->
        chain.asSequence()
            .filter { it != current && it !in failed }
            .mapNotNull(PresetModelCatalog::getById)
            .firstOrNull { it.provider !in blocked && providerIsAvailable(it.provider, apiKeys, settings) }
    }
}

/**
 * Sends a recording to the block's model, then along the models that do the
 * same job, so that one failing provider does not cost the user a recording.
 */
internal suspend fun AudioApiClient.transcribeAlongChain(
    block: ProcessingBlock,
    prompt: String,
    wavBytes: ByteArray,
    apiKeys: ApiKeys,
    settings: PresetRuntimeSettings,
    language: String,
    streamingEnabled: Boolean,
    owner: PresetWalkOwner = CoroutineWalkOwner,
    onFallback: (PresetModelDescriptor) -> Unit = {},
    onChunk: (PresetModelDescriptor, String) -> Unit = { _, _ -> },
): PresetModelAnswer {
    val chosen = resolveModel(block.model)
    require(chosen.modelType == PresetModelType.AUDIO) { "Incompatible model: ${block.model}" }
    return PresetModelWalk(
        first = chosen,
        chosenId = chosen.id,
        order = audioRetryOrder(chosen, apiKeys, settings),
        apiKeys = apiKeys,
        settings = settings,
        language = language,
        owner = owner,
    ).run(isFinal = { it is PresetNoSpeech }, onFallback = onFallback) { model ->
        executeStreaming(
            modelId = model.id,
            prompt = prompt,
            wavBytes = wavBytes,
            apiKeys = apiKeys,
            uiLanguage = language,
            streamingEnabled = streamingEnabled,
            inputLanguage = block.languageVars["input_language"],
            onChunk = { chunk -> onChunk(model, chunk) },
        )
    }
}

/**
 * The silence allowed once the recording is uploaded. It grows with the
 * recording and the model's usual latency; a slow upload does not use it up.
 */
internal fun audioRequestDeadlinePolicy(model: PresetModelDescriptor, wavBytes: Int): PresetRequestDeadlinePolicy {
    val latency = model.typicalLatencyMs?.toLong() ?: INTERACTIVE_DEFAULT_LATENCY_MILLIS
    val silence = maxOf(MINIMUM_AUDIO_SILENCE_MILLIS, latency * AUDIO_SILENCE_LATENCY_MULTIPLIER) +
        wavBytes / WAV_BYTES_PER_SILENCE_MILLI
    return PresetRequestDeadlinePolicy(
        connectTimeoutMillis = AUDIO_CONNECT_TIMEOUT_MILLIS,
        sendTimeoutMillis = AUDIO_SEND_STALL_MILLIS,
        responseStartTimeoutMillis = silence,
        firstTokenTimeoutMillis = silence,
        attemptTimeoutMillis = AUDIO_ATTEMPT_TIMEOUT_MILLIS,
    )
}

internal const val MINIMUM_AUDIO_SILENCE_MILLIS = 10_000L
internal const val AUDIO_SILENCE_LATENCY_MULTIPLIER = 3L

/** 16 kHz mono PCM: one tenth of the recording's duration. */
internal const val WAV_BYTES_PER_SILENCE_MILLI = 320L
private const val AUDIO_CONNECT_TIMEOUT_MILLIS = 10_000L
private const val AUDIO_SEND_STALL_MILLIS = 30_000L
private const val AUDIO_ATTEMPT_TIMEOUT_MILLIS = 600_000L
