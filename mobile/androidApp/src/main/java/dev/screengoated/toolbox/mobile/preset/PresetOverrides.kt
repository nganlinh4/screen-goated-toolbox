package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.preset.Preset
import dev.screengoated.toolbox.mobile.shared.preset.PresetHotkey
import dev.screengoated.toolbox.mobile.shared.preset.PresetType
import dev.screengoated.toolbox.mobile.shared.preset.ProcessingBlock
import dev.screengoated.toolbox.mobile.shared.preset.WindowGeometry
import dev.screengoated.toolbox.mobile.shared.preset.shippedPresetPrompts
import java.security.MessageDigest
import kotlinx.serialization.Serializable

@Serializable
data class StoredPresetOverrides(
    val version: Int = 1,
    val builtInOverrides: Map<String, PresetOverride> = emptyMap(),
    val customPresets: Map<String, Preset> = emptyMap(),
)

@Serializable
data class PresetOverride(
    val nameEn: String? = null,
    val nameVi: String? = null,
    val nameKo: String? = null,
    val presetType: PresetType? = null,
    val blocks: List<ProcessingBlock>? = null,
    val blockConnections: List<Pair<Int, Int>>? = null,
    val graphExplicit: Boolean? = null,
    val promptMode: String? = null,
    val textInputMode: String? = null,
    val audioSource: String? = null,
    val videoCaptureMethod: String? = null,
    val autoPaste: Boolean? = null,
    val autoPasteNewline: Boolean? = null,
    val hideRecordingUi: Boolean? = null,
    val continuousInput: Boolean? = null,
    val autoStopRecording: Boolean? = null,
    val hotkeys: List<PresetHotkey>? = null,
    val isMaster: Boolean? = null,
    val showControllerUi: Boolean? = null,
    val isFavorite: Boolean? = null,
    val isUpcoming: Boolean? = null,
    val windowGeometry: WindowGeometry? = null,
    val isHidden: Boolean? = null,
) {
    fun isEmpty(): Boolean {
        return nameEn == null &&
            nameVi == null &&
            nameKo == null &&
            presetType == null &&
            blocks == null &&
            blockConnections == null &&
            graphExplicit == null &&
            promptMode == null &&
            textInputMode == null &&
            audioSource == null &&
            videoCaptureMethod == null &&
            autoPaste == null &&
            autoPasteNewline == null &&
            hideRecordingUi == null &&
            continuousInput == null &&
            autoStopRecording == null &&
            hotkeys == null &&
            isMaster == null &&
            showControllerUi == null &&
            isFavorite == null &&
            isUpcoming == null &&
            windowGeometry == null &&
            isHidden == null
    }
}

fun Preset.applyOverride(override: PresetOverride): Preset {
    return copy(
        nameEn = override.nameEn ?: nameEn,
        nameVi = override.nameVi ?: nameVi,
        nameKo = override.nameKo ?: nameKo,
        presetType = override.presetType ?: presetType,
        blocks = override.blocks?.withCurrentPrompts(this) ?: blocks,
        blockConnections = override.blockConnections ?: blockConnections,
        graphExplicit = override.graphExplicit ?: graphExplicit,
        promptMode = override.promptMode ?: promptMode,
        textInputMode = override.textInputMode ?: textInputMode,
        audioSource = override.audioSource ?: audioSource,
        videoCaptureMethod = override.videoCaptureMethod ?: videoCaptureMethod,
        autoPaste = override.autoPaste ?: autoPaste,
        autoPasteNewline = override.autoPasteNewline ?: autoPasteNewline,
        hideRecordingUi = override.hideRecordingUi ?: hideRecordingUi,
        continuousInput = override.continuousInput ?: continuousInput,
        autoStopRecording = override.autoStopRecording ?: autoStopRecording,
        hotkeys = override.hotkeys ?: hotkeys,
        isMaster = override.isMaster ?: isMaster,
        showControllerUi = override.showControllerUi ?: showControllerUi,
        isFavorite = override.isFavorite ?: isFavorite,
        isUpcoming = override.isUpcoming ?: isUpcoming,
        windowGeometry = override.windowGeometry ?: windowGeometry,
    )
}

/**
 * An override holds all steps of an edited built-in, so without this it would keep the
 * prompts of the version it was edited in. A prompt that is still word for word one that
 * was released is not the user's own, and follows the current one, as on Windows.
 */
private fun List<ProcessingBlock>.withCurrentPrompts(canonical: Preset): List<ProcessingBlock> {
    if (size != canonical.blocks.size) return this
    return zip(canonical.blocks) { saved, current ->
        // Presets that ask first were released without a prompt of their own.
        val wasReleased = if (saved.prompt.isEmpty()) {
            canonical.promptMode == "dynamic"
        } else {
            promptFingerprint(saved.prompt) in shippedPresetPrompts
        }
        if (saved.blockType == current.blockType && wasReleased) saved.copy(prompt = current.prompt) else saved
    }
}

private fun promptFingerprint(prompt: String): String =
    MessageDigest.getInstance("SHA-256").digest(prompt.toByteArray())
        .joinToString("") { "%02x".format(it) }
        .take(16)

fun Preset.toFullOverride(): PresetOverride {
    return PresetOverride(
        nameEn = nameEn, nameVi = nameVi, nameKo = nameKo,
        presetType = presetType, blocks = blocks, blockConnections = blockConnections,
        graphExplicit = graphExplicit,
        promptMode = promptMode, textInputMode = textInputMode,
        audioSource = audioSource, videoCaptureMethod = videoCaptureMethod,
        autoPaste = autoPaste, autoPasteNewline = autoPasteNewline,
        hideRecordingUi = hideRecordingUi, continuousInput = continuousInput,
        autoStopRecording = autoStopRecording, hotkeys = hotkeys,
        isMaster = isMaster, showControllerUi = showControllerUi,
        isFavorite = isFavorite, isUpcoming = isUpcoming,
        windowGeometry = windowGeometry,
    )
}

fun Preset.toOverrideComparedTo(canonical: Preset): PresetOverride {
    return PresetOverride(
        nameEn = nameEn.takeIf { it != canonical.nameEn },
        nameVi = nameVi.takeIf { it != canonical.nameVi },
        nameKo = nameKo.takeIf { it != canonical.nameKo },
        presetType = presetType.takeIf { it != canonical.presetType },
        blocks = blocks.takeIf { it != canonical.blocks },
        blockConnections = blockConnections.takeIf { it != canonical.blockConnections },
        graphExplicit = graphExplicit.takeIf { it != canonical.graphExplicit },
        promptMode = promptMode.takeIf { it != canonical.promptMode },
        textInputMode = textInputMode.takeIf { it != canonical.textInputMode },
        audioSource = audioSource.takeIf { it != canonical.audioSource },
        videoCaptureMethod = videoCaptureMethod.takeIf { it != canonical.videoCaptureMethod },
        autoPaste = autoPaste.takeIf { it != canonical.autoPaste },
        autoPasteNewline = autoPasteNewline.takeIf { it != canonical.autoPasteNewline },
        hideRecordingUi = hideRecordingUi.takeIf { it != canonical.hideRecordingUi },
        continuousInput = continuousInput.takeIf { it != canonical.continuousInput },
        autoStopRecording = autoStopRecording.takeIf { it != canonical.autoStopRecording },
        hotkeys = hotkeys.takeIf { it != canonical.hotkeys },
        isMaster = isMaster.takeIf { it != canonical.isMaster },
        showControllerUi = showControllerUi.takeIf { it != canonical.showControllerUi },
        isFavorite = isFavorite.takeIf { it != canonical.isFavorite },
        isUpcoming = isUpcoming.takeIf { it != canonical.isUpcoming },
        windowGeometry = windowGeometry.takeIf { it != canonical.windowGeometry },
    )
}
