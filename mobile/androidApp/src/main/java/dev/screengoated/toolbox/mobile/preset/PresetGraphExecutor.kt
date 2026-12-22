package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.AppToastBus
import dev.screengoated.toolbox.mobile.shared.preset.BlockType
import dev.screengoated.toolbox.mobile.shared.preset.Preset
import dev.screengoated.toolbox.mobile.shared.preset.PresetInput
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

internal class PresetGraphExecutor(
    private val textApiClient: TextApiClient,
    private val audioApiClient: AudioApiClient? = null,
    private val visionApiClient: VisionApiClient,
    private val apiKeys: () -> ApiKeys,
    private val runtimeSettings: () -> PresetRuntimeSettings,
    private val uiLanguage: () -> String,
    private val executionState: MutableStateFlow<PresetExecutionState>,
    private val sessionOwnership: PresetSessionOwnership = PresetSessionOwnership(executionState),
    private val toastBus: AppToastBus,
    private val postProcessActions: () -> PresetPostProcessActions = { NoOpPostProcessActions },
    private val historyRecorder: dev.screengoated.toolbox.mobile.history.PresetHistoryRecorder =
        dev.screengoated.toolbox.mobile.history.NoOpPresetHistoryRecorder,
) {
    private val audioBlockExecutor by lazy {
        PresetAudioBlockExecutor(
            audioApiClient = requireNotNull(audioApiClient) {
                "AudioApiClient is required before executing AUDIO blocks."
            },
            apiKeys = apiKeys,
            runtimeSettings = runtimeSettings,
            uiLanguage = uiLanguage,
            executionState = executionState,
            sessionOwnership = sessionOwnership,
            historyRecorder = historyRecorder,
        )
    }

    suspend fun executeGraph(
        sessionId: String,
        preset: Preset,
        input: PresetInput,
    ) {
        sessionOwnership.ensureActive(sessionId)
        val inputText = when (input) {
            is PresetInput.Text -> input.text
            else -> ""
        }
        val normalizedEdges = preset.normalizedConnections()
        val incoming = MutableList(preset.blocks.size) { mutableListOf<Int>() }
        normalizedEdges.forEach { (from, to) ->
            incoming[to].add(from)
        }

        val executionOrder = preset.reachableExecutionOrder(normalizedEdges)
        val outputs: MutableMap<Int, String> = java.util.concurrent.ConcurrentHashMap()
        val running = executionOrder.toSet()
        val overlayIndexes = executionOrder.filter { index ->
            val block = preset.blocks[index]
            if (!block.showOverlay) {
                return@filter false
            }
            when (block.blockType) {
                BlockType.TEXT -> block.renderMode in supportedMarkdownRenderModes
                BlockType.IMAGE -> block.renderMode in supportedMarkdownRenderModes
                BlockType.AUDIO -> block.renderMode in supportedMarkdownRenderModes
                BlockType.INPUT_ADAPTER -> true
            }
        }
        val overlayOrder = overlayIndexes.withIndex().associate { it.value to it.index }

        overlayIndexes.forEach { index ->
            val block = preset.blocks[index]
            val initialModel = block.model
                .takeUnless { block.blockType == BlockType.INPUT_ADAPTER }
                ?.let(PresetModelCatalog::getById)
            val resultWindowId = PresetResultWindowId(sessionId = sessionId, blockIdx = index)
            val initialText = if (block.blockType == BlockType.INPUT_ADAPTER) {
                inputAdapterOverlayContent(input, uiLanguage()).orEmpty()
            } else {
                ""
            }
            val initialLoading = block.blockType != BlockType.INPUT_ADAPTER
            executionState.update {
                it.withWindowState(
                    PresetResultWindowState(
                        id = resultWindowId,
                        blockIdx = index,
                        title = preset.nameEn,
                        markdownText = initialText,
                        isLoading = initialLoading,
                        loadingStatusText = null,
                        isStreaming = false,
                        renderMode = if (block.blockType == BlockType.INPUT_ADAPTER) "markdown" else block.renderMode,
                        overlayOrder = overlayOrder.getOrElse(index) { 0 },
                        modelId = initialModel?.id.orEmpty(),
                        modelProvider = initialModel?.provider,
                    ).let { state ->
                        if (block.blockType == BlockType.INPUT_ADAPTER) state.withInputAdapterMedia(input, initialText) else state
                    },
                )
            }
        }

        runPresetDataflow(executionOrder, incoming) { index ->
            sessionOwnership.ensureActive(sessionId)
            val block = preset.blocks[index]
            val shouldSurfaceOverlay = index in overlayOrder
            if (shouldSkipDownstreamBlock(incoming[index], running, outputs) { preset.blocks[it].blockType == BlockType.INPUT_ADAPTER }) {
                outputs[index] = ""
                executionState.update { it.withoutWindowState(PresetResultWindowId(sessionId = sessionId, blockIdx = index)) }
                return@runPresetDataflow
            }
            // Isolate per-block errors so one failure doesn't kill all sibling overlays.
            // (Matches Windows: each block's error renders in its own window via per-HWND state.)
            try {
                when (block.blockType) {
                    BlockType.INPUT_ADAPTER -> executeInputAdapterBlock(
                        preset = preset,
                        input = input,
                        inputText = inputText,
                        index = index,
                        overlayOrder = overlayOrder,
                        outputs = outputs,
                        shouldSurfaceOverlay = shouldSurfaceOverlay,
                        sessionId = sessionId,
                    )

                    BlockType.TEXT -> executeTextBlock(
                        preset = preset,
                        inputText = inputText,
                        index = index,
                        incoming = incoming,
                        outputs = outputs,
                        overlayOrder = overlayOrder,
                        shouldSurfaceOverlay = shouldSurfaceOverlay,
                        sessionId = sessionId,
                    )

                    BlockType.IMAGE -> executeImageBlock(
                        preset = preset,
                        imageBytes = (input as? PresetInput.Image)?.pngBytes
                            ?: error("Image bytes required for IMAGE block"),
                        index = index,
                        incoming = incoming,
                        outputs = outputs,
                        overlayOrder = overlayOrder,
                        shouldSurfaceOverlay = shouldSurfaceOverlay,
                        sessionId = sessionId,
                    )

                    BlockType.AUDIO -> audioBlockExecutor.execute(
                        preset = preset,
                        input = (input as? PresetInput.Audio)
                            ?: error("Audio bytes required for AUDIO block"),
                        index = index,
                        incoming = incoming,
                        outputs = outputs,
                        overlayOrder = overlayOrder,
                        shouldSurfaceOverlay = shouldSurfaceOverlay,
                        sessionId = sessionId,
                        onFallback = { next ->
                            if (shouldSurfaceOverlay) emitRetryingWindowState(preset, sessionId, index, overlayOrder, next)
                        },
                    )
                }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e // Don't swallow coroutine cancellation
            } catch (e: Exception) {
                sessionOwnership.ensureActive(sessionId)
                // The shared classifier words the cause; a credential notice also shows over a visible window.
                val failure = presetUserFailure(e)
                val visibleError = presetStepMessage(e, uiLanguage(), preset.nameEn)
                if (!shouldSurfaceOverlay || failure.kind.isCredential) {
                    sessionOwnership.owned(sessionId) { toastBus.show(visibleError) }
                }
                // Emit per-window error state; other overlays continue unaffected
                outputs[index] = ""
                if (shouldSurfaceOverlay) {
                    val resultWindowId = PresetResultWindowId(sessionId = sessionId, blockIdx = index)
                    executionState.update {
                        it.withWindowState(
                            PresetResultWindowState(
                                id = resultWindowId,
                                blockIdx = index,
                                title = preset.nameEn,
                                markdownText = visibleError,
                                isLoading = false,
                                loadingStatusText = null,
                                isStreaming = false,
                                isError = true,
                                renderMode = block.renderMode,
                                overlayOrder = overlayOrder.getOrElse(index) { 0 },
                            ),
                        )
                    }
                }
            }

            // ── Centralized per-block post-processing (matches Windows step.rs) ──
            sessionOwnership.ensureActive(sessionId)
            sessionOwnership.owned(sessionId) {
                val blockOutput = outputs[index] ?: ""
                if (block.autoCopy) {
                    when {
                        block.blockType == BlockType.INPUT_ADAPTER && input is PresetInput.Image ->
                            postProcessActions().handleAutoCopyImage(block, input.pngBytes, sessionOwnership.effectLease(sessionId))

                        blockOutput.isNotBlank() ->
                            postProcessActions().handleAutoCopy(block, blockOutput, sessionOwnership.effectLease(sessionId))
                    }
                }
                if (blockOutput.isNotBlank()) {
                    if (block.autoSpeak) {
                        postProcessActions().handleAutoSpeak(block, blockOutput, index, sessionOwnership.effectLease(sessionId))
                    }
                }
            }
        }

        // Auto-paste after ALL blocks complete (matches Windows post_process.rs)
        val shouldSkipFinalAutoPaste = (input as? PresetInput.Audio)?.isStreamingResult == true
        if (preset.autoPaste && !shouldSkipFinalAutoPaste) {
            sessionOwnership.owned(sessionId) { postProcessActions().handleAutoPaste(sessionOwnership.effectLease(sessionId)) }
        }
    }

    private fun executeInputAdapterBlock(
        preset: Preset,
        input: PresetInput,
        inputText: String,
        index: Int,
        overlayOrder: Map<Int, Int>,
        outputs: MutableMap<Int, String>,
        shouldSurfaceOverlay: Boolean,
        sessionId: String,
    ) {
        outputs[index] = inputText
        if (input is PresetInput.Audio) {
            sessionOwnership.owned(sessionId) { historyRecorder.recordAudioResult(
                block = preset.blocks[index],
                wavBytes = input.wavBytes,
                resultText = preset.name(uiLanguage()),
            ) }
        }
        if (!shouldSurfaceOverlay) {
            return
        }
        val resultWindowId = PresetResultWindowId(sessionId = sessionId, blockIdx = index)
        val content = inputAdapterOverlayContent(input, uiLanguage()) ?: return
        executionState.update {
            it.withWindowState(
                PresetResultWindowState(
                    id = resultWindowId,
                    blockIdx = index,
                    title = preset.nameEn,
                    markdownText = content,
                    isLoading = false,
                    loadingStatusText = null,
                    isStreaming = false,
                    renderMode = "markdown",
                    overlayOrder = overlayOrder.getOrElse(index) { 0 },
                ).withInputAdapterMedia(input, content),
            )
        }
    }

    private suspend fun executeStreamingBlock(
        preset: Preset,
        index: Int,
        outputs: MutableMap<Int, String>,
        overlayOrder: Map<Int, Int>,
        shouldSurfaceOverlay: Boolean,
        sessionId: String,
        recordResult: (finalResult: String) -> Unit,
        attempt: suspend (modelId: String, apiKeys: ApiKeys, onChunk: (String) -> Unit) -> Result<String>,
    ) {
        val block = preset.blocks[index]
        val blockBuffer = StringBuilder()
        val resultWindowId = PresetResultWindowId(sessionId = sessionId, blockIdx = index)
        val shouldSurfaceStreaming =
            shouldSurfaceOverlay &&
                block.surfaceStreamingEnabled()
        val currentApiKeys = apiKeys()
        val currentRuntimeSettings = runtimeSettings()
        val retryOrder = retryChainKindForBlockType(block.blockType)
            ?.takeUnless { PresetModelCatalog.isNonLlm(block.model) }
            ?.let { PresetAttemptOrder(it, block.model, block.searchEnabled, currentApiKeys, currentRuntimeSettings) }
        val firstId = retryOrder?.initialId() ?: block.model
        val first = PresetModelCatalog.getById(firstId) ?: error("Unknown model config: $firstId")
        val expectedType = when (block.blockType) {
            BlockType.IMAGE -> PresetModelType.VISION
            BlockType.TEXT -> PresetModelType.TEXT
            else -> error("Unsupported block type: ${block.blockType}")
        }
        require(first.modelType == expectedType) { "Incompatible model: $firstId" }
        requireExplicitSearchOptIn(first, block.searchEnabled)

        val answer = PresetModelWalk(
            first = first,
            chosenId = block.model,
            order = retryOrder,
            apiKeys = currentApiKeys,
            settings = currentRuntimeSettings,
            language = uiLanguage(),
            owner = sessionOwnership.walkOwner(sessionId),
        ).run(
            onFallback = { next ->
                blockBuffer.clear()
                if (shouldSurfaceOverlay) emitRetryingWindowState(preset, sessionId, index, overlayOrder, next)
            },
        ) { model ->
            if (shouldSurfaceOverlay) {
                executionState.update { state ->
                    val window = state.resultWindows.firstOrNull { it.id == resultWindowId }
                    if (window == null || window.modelId == model.id) state
                    else state.withWindowState(window.copy(modelId = model.id, modelProvider = model.provider))
                }
            }
            attempt(model.id, currentApiKeys) { chunk ->
                if (chunk.startsWith(TextApiClient.WIPE_SIGNAL)) {
                    blockBuffer.clear()
                    blockBuffer.append(chunk.removePrefix(TextApiClient.WIPE_SIGNAL))
                } else {
                    blockBuffer.append(chunk)
                }
                if (shouldSurfaceStreaming) {
                    executionState.update {
                        it.withWindowState(
                            PresetResultWindowState(
                                id = resultWindowId,
                                blockIdx = index,
                                title = preset.nameEn,
                                markdownText = blockBuffer.toString(),
                                isLoading = false,
                                loadingStatusText = null,
                                isStreaming = true,
                                renderMode = block.renderMode,
                                overlayOrder = overlayOrder.getValue(index),
                                modelId = model.id,
                                modelProvider = model.provider,
                            ),
                        )
                    }
                }
            }
        }

        val finalResult = answer.text
        outputs[index] = finalResult
        sessionOwnership.owned(sessionId) { recordResult(finalResult) }

        if (!shouldSurfaceOverlay) {
            return
        }
        executionState.update {
            it.withWindowState(
                PresetResultWindowState(
                    id = resultWindowId,
                    blockIdx = index,
                    title = preset.nameEn,
                    markdownText = finalResult,
                    isLoading = false,
                    loadingStatusText = null,
                    isStreaming = false,
                    renderMode = block.renderMode,
                    overlayOrder = overlayOrder.getValue(index),
                    modelId = answer.model.id,
                    modelProvider = answer.model.provider,
                ),
            )
        }
    }

    private suspend fun executeTextBlock(
        preset: Preset,
        inputText: String,
        index: Int,
        incoming: List<List<Int>>,
        outputs: MutableMap<Int, String>,
        overlayOrder: Map<Int, Int>,
        shouldSurfaceOverlay: Boolean,
        sessionId: String,
    ) {
        val block = preset.blocks[index]
        val sourceText = incoming[index]
            .mapNotNull(outputs::get)
            .filter { it.isNotBlank() }
            .joinToString(separator = "\n\n")
            .ifBlank { inputText }

        executeStreamingBlock(
            preset = preset,
            index = index,
            outputs = outputs,
            overlayOrder = overlayOrder,
            shouldSurfaceOverlay = shouldSurfaceOverlay,
            sessionId = sessionId,
            recordResult = { finalResult ->
                historyRecorder.recordTextResult(
                    block = block,
                    sourceText = sourceText,
                    resultText = finalResult,
                )
            },
            attempt = { modelId, attemptApiKeys, onChunk ->
                textApiClient.executeStreaming(
                    modelId = modelId,
                    prompt = block.resolvePrompt(),
                    inputText = sourceText,
                    apiKeys = attemptApiKeys,
                    uiLanguage = uiLanguage(),
                    searchLabel = preset.name(uiLanguage()),
                    streamingEnabled = requireNotNull(PresetModelCatalog.getById(modelId))
                        .transportStreamingEnabled(),
                    searchEnabled = block.searchEnabled,
                    targetLanguage = block.gtxTargetLanguage(),
                    onChunk = onChunk,
                )
            },
        )
    }

    private suspend fun executeImageBlock(
        preset: Preset,
        imageBytes: ByteArray,
        index: Int,
        incoming: List<List<Int>>,
        outputs: MutableMap<Int, String>,
        overlayOrder: Map<Int, Int>,
        shouldSurfaceOverlay: Boolean,
        sessionId: String,
    ) {
        val block = preset.blocks[index]
        require(!block.searchEnabled) { "SEARCH_UNSUPPORTED:image" }
        // For chained blocks, previous text output can augment the prompt
        val priorText = incoming[index]
            .mapNotNull(outputs::get)
            .filter { it.isNotBlank() }
            .joinToString(separator = "\n\n")

        val finalPrompt = if (priorText.isNotBlank()) {
            "${block.resolvePrompt()}\n\n$priorText"
        } else {
            block.resolvePrompt()
        }

        executeStreamingBlock(
            preset = preset,
            index = index,
            outputs = outputs,
            overlayOrder = overlayOrder,
            shouldSurfaceOverlay = shouldSurfaceOverlay,
            sessionId = sessionId,
            recordResult = { finalResult ->
                historyRecorder.recordImageResult(
                    block = block,
                    imageBytes = imageBytes,
                    resultText = finalResult,
                )
            },
            attempt = { modelId, attemptApiKeys, onChunk ->
                visionApiClient.executeStreaming(
                    modelId = modelId,
                    prompt = finalPrompt,
                    imageBytes = imageBytes,
                    apiKeys = attemptApiKeys,
                    uiLanguage = uiLanguage(),
                    streamingEnabled = requireNotNull(PresetModelCatalog.getById(modelId))
                        .transportStreamingEnabled(),
                    onChunk = onChunk,
                )
            },
        )
    }

    private fun emitRetryingWindowState(
        preset: Preset,
        sessionId: String,
        blockIndex: Int,
        overlayOrder: Map<Int, Int>,
        model: PresetModelDescriptor,
    ) {
        executionState.update {
            it.withWindowState(
                PresetResultWindowState(
                    id = PresetResultWindowId(sessionId = sessionId, blockIdx = blockIndex),
                    blockIdx = blockIndex,
                    title = preset.nameEn,
                    markdownText = "",
                    isLoading = true,
                    loadingStatusText = retryStatusText(model.fullName),
                    isStreaming = false,
                    renderMode = preset.blocks[blockIndex].renderMode,
                    overlayOrder = overlayOrder.getValue(blockIndex),
                    modelId = model.id,
                    modelProvider = model.provider,
                ),
            )
        }
    }

    private fun retryStatusText(modelName: String): String = when (uiLanguage()) {
        "vi" -> "(Đang thử lại $modelName...)"
        "ko" -> "($modelName 재시도 중...)"
        else -> "(Retrying $modelName...)"
    }
}
