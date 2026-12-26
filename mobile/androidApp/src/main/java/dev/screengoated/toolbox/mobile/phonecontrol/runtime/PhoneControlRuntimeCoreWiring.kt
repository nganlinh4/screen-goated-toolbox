package dev.screengoated.toolbox.mobile.phonecontrol.runtime

import android.content.Context
import android.os.Environment
import dev.screengoated.toolbox.mobile.phonecontrol.capability.CapabilityState
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidControlHostDispatcher
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidEyesPlatform
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidHandsPlatform
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidHostEyes
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidHostHands
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidHostOrbAudio
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidHostStage
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidHostTransport
import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidSpeechPlaybackSink
import dev.screengoated.toolbox.mobile.phonecontrol.core.BatchPassCheckOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreBridge
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreNative
import dev.screengoated.toolbox.mobile.phonecontrol.core.OrbAudioUiSink
import dev.screengoated.toolbox.mobile.phonecontrol.core.SpeechPlaybackSink
import dev.screengoated.toolbox.mobile.phonecontrol.core.StageStateSink
import dev.screengoated.toolbox.mobile.phonecontrol.core.ResolvedTargetVetOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.core.decodeBatchPassCheckEnvelope
import dev.screengoated.toolbox.mobile.phonecontrol.core.decodeVetResolvedTargetEnvelope
import dev.screengoated.toolbox.mobile.phonecontrol.provider.PhoneControlArtifactStore
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.AndroidChromeCdpProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.grounding.VisualGroundingProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.privileged.PrivilegedCommandProviderRegistry
import dev.screengoated.toolbox.mobile.phonecontrol.ui.PhoneControlPowerPreferences
import dev.screengoated.toolbox.mobile.service.tts.AudioTrackPlayer
import java.io.Closeable
import java.util.concurrent.atomic.AtomicReference
import okhttp3.OkHttpClient

/** Bundles the Android host dispatcher and owned platform resources for one Control session. */
internal class AndroidControlCoreSessionHost(
    val dispatcher: AndroidControlHostDispatcher,
    private val audioPlayer: AudioTrackPlayer,
    private val cdpProvider: AndroidChromeCdpProvider,
    private val artifacts: PhoneControlArtifactStore,
) : Closeable {
    override fun close() {
        runCatching { dispatcher.close() }
        runCatching { cdpProvider.close() }
        runCatching { artifacts.close() }
        runCatching { audioPlayer.endCommunicationSession() }
        runCatching { audioPlayer.release() }
    }
}

internal fun resolveAndroidUserFolders(context: Context): List<List<String>> {
    val folders = mutableListOf<List<String>>()
    runCatching { context.filesDir?.takeIf { it.exists() || it.mkdirs() } }
        .getOrNull()
        ?.let { folders.add(listOf("AppFiles", it.absolutePath)) }
    val publicDirs = listOf(
        "Downloads" to Environment.DIRECTORY_DOWNLOADS,
        "Documents" to Environment.DIRECTORY_DOCUMENTS,
    )
    for ((label, type) in publicDirs) {
        val dir = runCatching { Environment.getExternalStoragePublicDirectory(type) }.getOrNull()
        if (dir != null && dir.exists() && dir.canRead()) {
            folders.add(listOf(label, dir.absolutePath))
        }
    }
    return folders
}

internal fun resolveAndroidShellCapability(context: Context): Pair<Boolean, String> {
    val selectedId = PhoneControlPowerPreferences.current(context)?.elevatedProviderId
        ?: return false to ""
    val provider = PrivilegedCommandProviderRegistry.find(selectedId)
        ?: return false to ""
    val ready = runCatching { provider.probe(context).state == CapabilityState.READY }
        .getOrDefault(false)
    return if (ready) true to selectedId else false to ""
}

internal fun bridgeVetResolvedTarget(
    bridge: ControlCoreBridge,
    handleProvider: () -> Long,
    reqJson: ByteArray,
): ResolvedTargetVetOutcome {
    val handle = handleProvider()
    if (handle == 0L) return ResolvedTargetVetOutcome.Unavailable("session not running")
    return try {
        decodeVetResolvedTargetEnvelope(bridge.vetResolvedTarget(handle, reqJson))
    } catch (error: Throwable) {
        ResolvedTargetVetOutcome.Unavailable(error.message ?: error.javaClass.simpleName)
    }
}

internal fun bridgeCheckBatchPass(
    bridge: ControlCoreBridge,
    handleProvider: () -> Long,
    reqJson: ByteArray,
): BatchPassCheckOutcome {
    val handle = handleProvider()
    if (handle == 0L) return BatchPassCheckOutcome.Unchecked("session not running")
    return try {
        decodeBatchPassCheckEnvelope(bridge.checkBatchPass(handle, reqJson))
    } catch (error: Throwable) {
        BatchPassCheckOutcome.Unchecked(error.message ?: error.javaClass.simpleName)
    }
}

internal fun buildAndroidControlCoreSessionHost(
    context: Context,
    httpClient: OkHttpClient,
    visualEvidenceEnabled: () -> Boolean,
    conversationSurfaceSuppressed: () -> Boolean,
    setupNoticeProvider: () -> String?,
    orbUiSink: OrbAudioUiSink,
    stageStateSink: StageStateSink,
    vetResolvedTarget: (ByteArray) -> ResolvedTargetVetOutcome = {
        ResolvedTargetVetOutcome.Unavailable("target vetting bridge unavailable")
    },
    checkBatchPass: (ByteArray) -> BatchPassCheckOutcome = {
        BatchPassCheckOutcome.Unchecked("batch pass check bridge unavailable")
    },
): AndroidControlCoreSessionHost {
    val appContext = context.applicationContext
    val artifacts = PhoneControlArtifactStore()
    val cdpProvider = AndroidChromeCdpProvider(appContext, artifacts)
    val groundingProvider = VisualGroundingProvider(appContext)
    val audioPlayer = AudioTrackPlayer(appContext).apply { beginCommunicationSession() }
    val rawPlayback = AndroidSpeechPlaybackSink(audioPlayer)
    val gatedPlayback = object : SpeechPlaybackSink by rawPlayback {
        override fun playPcm24k(pcm16Le: ByteArray) {
            if (!conversationSurfaceSuppressed()) {
                rawPlayback.playPcm24k(pcm16Le)
            }
        }
    }
    val eyes = AndroidHostEyes(
        platform = AndroidEyesPlatform(
            context = appContext,
            cdpProvider = cdpProvider,
            artifacts = artifacts,
            groundingProvider = groundingProvider,
        ),
        visualEvidenceEnabled = visualEvidenceEnabled,
    )
    val handsRef = AtomicReference<AndroidHostHands?>(null)
    val hands = AndroidHostHands(
        eyes = eyes,
        platform = AndroidHandsPlatform(
            context = appContext,
            cdpProvider = cdpProvider,
            artifacts = artifacts,
            isInputHeld = { handsRef.get()?.isInputHeld() == true },
        ),
        vetResolvedTarget = vetResolvedTarget,
        checkBatchPass = checkBatchPass,
    ).also { handsRef.set(it) }
    val transport = AndroidHostTransport(
        httpClient = httpClient,
        onStreamChunk = { reqId, delta ->
            if (delta.isNotEmpty()) {
                runCatching {
                    ControlCoreNative.nativeOnStreamChunk(reqId, delta.toByteArray(Charsets.UTF_8))
                }
            }
        },
    )
    val orbAudio = AndroidHostOrbAudio(
        playback = gatedPlayback,
        uiSink = orbUiSink,
        setupNoticeProvider = setupNoticeProvider,
    )
    val stage = AndroidHostStage(sink = stageStateSink)
    val dispatcher = AndroidControlHostDispatcher(
        eyes = eyes,
        hands = hands,
        transport = transport,
        orbAudio = orbAudio,
        stage = stage,
    )
    return AndroidControlCoreSessionHost(
        dispatcher = dispatcher,
        audioPlayer = audioPlayer,
        cdpProvider = cdpProvider,
        artifacts = artifacts,
    )
}
