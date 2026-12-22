package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.preset.Preset
import dev.screengoated.toolbox.mobile.shared.preset.PresetInput
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

internal class PresetAudioBlockExecutor(
    private val audioApiClient: AudioApiClient,
    private val apiKeys: () -> ApiKeys,
    private val runtimeSettings: () -> PresetRuntimeSettings,
    private val uiLanguage: () -> String,
    private val executionState: MutableStateFlow<PresetExecutionState>,
    private val sessionOwnership: PresetSessionOwnership,
    private val historyRecorder: dev.screengoated.toolbox.mobile.history.PresetHistoryRecorder,
) {
    suspend fun execute(
        preset: Preset,
        input: PresetInput.Audio,
        index: Int,
        incoming: List<List<Int>>,
        outputs: MutableMap<Int, String>,
        overlayOrder: Map<Int, Int>,
        shouldSurfaceOverlay: Boolean,
        sessionId: String,
        onFallback: (PresetModelDescriptor) -> Unit,
    ) {
        val block = preset.blocks[index]
        val chosen = audioApiClient.resolveModel(block.model)
        require(chosen.modelType == PresetModelType.AUDIO) { "Incompatible model: ${block.model}" }
        val priorText = incoming[index]
            .mapNotNull(outputs::get)
            .filter { it.isNotBlank() }
            .joinToString(separator = "\n\n")
        val finalPrompt = listOf(block.resolvePrompt(), priorText)
            .filter { it.isNotBlank() }
            .joinToString(separator = "\n\n")
        val streamingEnabled = block.renderMode != "markdown" && block.streamingEnabled

        fun show(model: PresetModelDescriptor, text: String, isStreaming: Boolean) {
            executionState.update { it.withWindowState(
                PresetResultWindowState(
                    id = PresetResultWindowId(sessionId = sessionId, blockIdx = index),
                    blockIdx = index,
                    title = preset.nameEn,
                    markdownText = text,
                    isLoading = false,
                    loadingStatusText = null,
                    isStreaming = isStreaming,
                    renderMode = block.renderMode,
                    overlayOrder = overlayOrder.getValue(index),
                    modelId = model.id,
                    modelProvider = model.provider,
                ),
            ) }
        }

        val shown = StringBuilder()
        val answer = preset.precomputedAudioForBlock(index, input.precomputedTranscript)
            ?.let { PresetModelAnswer(chosen, it) }
            ?: audioApiClient.transcribeAlongChain(
                block = block,
                prompt = finalPrompt,
                wavBytes = input.wavBytes,
                apiKeys = apiKeys(),
                settings = runtimeSettings(),
                language = uiLanguage(),
                streamingEnabled = streamingEnabled,
                owner = sessionOwnership.walkOwner(sessionId),
                onFallback = { next ->
                    shown.clear()
                    onFallback(next)
                },
                onChunk = { model, chunk ->
                    shown.append(chunk)
                    if (shouldSurfaceOverlay && streamingEnabled) show(model, shown.toString(), isStreaming = true)
                },
            )

        sessionOwnership.ensureActive(sessionId)
        outputs[index] = answer.text
        sessionOwnership.owned(sessionId) { historyRecorder.recordAudioResult(
            block = block,
            wavBytes = input.wavBytes,
            resultText = answer.text,
        ) }
        if (shouldSurfaceOverlay) show(answer.model, answer.text, isStreaming = input.isStreamingResult)
    }
}
