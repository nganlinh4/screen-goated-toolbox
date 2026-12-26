package dev.screengoated.toolbox.mobile.phonecontrol.runtime

import android.content.Context
import dev.screengoated.toolbox.mobile.capture.AudioCaptureController
import dev.screengoated.toolbox.mobile.capture.AudioCaptureReadException
import dev.screengoated.toolbox.mobile.phonecontrol.GeneratedPhoneControlContract
import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog as Log
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreBridge
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreHostCallback
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreSessionConfig
import dev.screengoated.toolbox.mobile.phonecontrol.core.JniControlCoreBridge
import dev.screengoated.toolbox.mobile.phonecontrol.core.OrbAudioUiSink
import dev.screengoated.toolbox.mobile.phonecontrol.core.StageStateSink
import dev.screengoated.toolbox.mobile.phonecontrol.core.encodePcm16Le
import dev.screengoated.toolbox.mobile.phonecontrol.memory.PhoneControlMemoryRepository
import dev.screengoated.toolbox.mobile.shared.live.LiveSessionConfig
import dev.screengoated.toolbox.mobile.shared.live.SourceMode
import dev.screengoated.toolbox.mobile.storage.ProjectionConsentStore
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import okhttp3.OkHttpClient

/**
 * Android Phone Control session runtime backed by the shared Rust Dual-Core
 * thinking engine (`libsgt_control_core.so`) via [ControlCoreBridge].
 */
internal class PhoneControlRuntime(
    private val context: Context?,
    private val httpClient: OkHttpClient,
    private val projectionConsentStore: ProjectionConsentStore,
    private val apiKey: String,
    private val voiceName: String,
    private val memoryRepository: PhoneControlMemoryRepository,
    observer: PhoneControlRuntimeObserver,
    private val groqApiKey: String = "",
    private val uiLanguage: String = "en",
    private val verboseLogging: Boolean = false,
    private val textDiagnosticsEnabled: Boolean = false,
    private val shellCapabilityProvider: () -> Pair<Boolean, String> = {
        context?.applicationContext?.let(::resolveAndroidShellCapability) ?: (false to "")
    },
    private val setupNoticeProvider: () -> String? = { null },
    private val controlCoreBridge: ControlCoreBridge = JniControlCoreBridge(),
    private val hostCallbackFactory: ((OrbAudioUiSink, StageStateSink) -> ControlCoreHostCallback)? = null,
    private val onHostClosed: (() -> Unit)? = null,
    private val enableMicrophoneCapture: Boolean = true,
    private val onUserInterfaceGoalFinished: (PhoneControlUiGoalCompletion) -> Unit = {},
) {
    private val appContext: Context by lazy { requireNotNull(context).applicationContext }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val running = AtomicBoolean(false)
    private val stopRequested = AtomicBoolean(false)
    private val endedWithError = AtomicBoolean(false)
    private val resourcesReleased = AtomicBoolean(false)
    private val transportReady = AtomicBoolean(false)
    private val visualEvidenceEnabled = AtomicBoolean(true)
    private val sessionHandle = AtomicLong(0L)
    private val audioFramesSent = AtomicLong(0L)
    private val goalTracker = PhoneControlUiGoalTracker(onUserInterfaceGoalFinished)
    private val protectedCheckpointGoalId = AtomicLong(NO_PROTECTED_CHECKPOINT_GOAL)
    private val memoryTurnTracker = PhoneControlMemoryTurnTracker(
        PhoneControlMemoryTurnRecorder(memoryRepository),
    )
    private val statusPublisher = PhoneControlRuntimeStatusPublisher(
        observer = observer,
        isTransportReady = transportReady::get,
    )
    private val setupSession = PhoneControlSetupSessionRuntime(
        onBegin = { statusPublisher.clearListeningLevel() },
        onResetRequested = {
            val handle = sessionHandle.get()
            if (handle != 0L) {
                runCatching { controlCoreBridge.userTakeover(handle, "withdrawn") }
            }
        },
        onInputResumed = { source ->
            statusPublisher.clearConversation()
            val handle = sessionHandle.get()
            if (handle != 0L) {
                runCatching { controlCoreBridge.setSwitches(handle, true, true) }
            }
            statusPublisher.publish(
                phase = PhoneControlRuntimePhase.LISTENING,
                code = PhoneControlRuntimeCode.READY,
                message = "Ready for a voice command.",
            )
            Log.i(TAG, "setup_session_state state=ready input_admitted=true source=$source")
        },
    )

    private var sessionHost: AndroidControlCoreSessionHost? = null
    private var micJob: Job? = null

    private val orbUiSink = object : OrbAudioUiSink {
        override fun onOrbState(state: String, caption: String?, iconOverride: String?) {
            handleOrbState(state, caption, iconOverride)
        }

        override fun onSoundLevel(level: Float) {
            if (!conversationSurfaceSuppressed()) {
                statusPublisher.updateListeningLevel(level)
            }
        }

        override fun onRestoreHome() {
            if (!conversationSurfaceSuppressed()) {
                statusPublisher.updateOrbPresentation(
                    GeneratedPhoneControlContract.ORB_STATE_IDLE,
                    null,
                )
            }
        }

        override fun onSetupNotice(message: String) {
            if (message.isNotBlank()) {
                Log.i(TAG, "control_core_notice")
            }
        }
    }

    private val stageStateSink = object : StageStateSink {
        override fun onCaption(input: String?, output: String?) {
            if (conversationSurfaceSuppressed()) return
            statusPublisher.updateCaption(input = input, output = output)
            if (!input.isNullOrBlank()) memoryTurnTracker.onUserHeard(input)
            if (!output.isNullOrBlank()) memoryTurnTracker.onAssistantSaid(output)
        }

        override fun onResult(summary: String?, payload: JsonObject) {
            if (conversationSurfaceSuppressed() || summary.isNullOrBlank()) return
            statusPublisher.updateCaption(output = summary)
            memoryTurnTracker.onAssistantSaid(summary)
        }

        override fun onJobState(label: String?, active: Boolean) {
            if (active && !conversationSurfaceSuppressed()) {
                statusPublisher.publish(
                    phase = PhoneControlRuntimePhase.WORKING,
                    code = PhoneControlRuntimeCode.WORKING,
                    message = label?.ifBlank { "Working on your request…" } ?: "Working on your request…",
                )
            }
        }

        override fun onTaskFinished(goalId: Long?, status: String, summary: String) {
            val suppressed = conversationSurfaceSuppressed()
            goalTracker.onTaskFinished(goalId, status)
            if (!suppressed && summary.isNotBlank()) {
                memoryTurnTracker.onTaskFinished(summary)
            }
        }

        override fun onWatching(watching: Boolean) {
            if (watching && !conversationSurfaceSuppressed()) {
                statusPublisher.updateOrbPresentation("wait", null)
            }
        }

        override fun onClear(ids: List<String>) {
            if (ids.isEmpty() && !conversationSurfaceSuppressed()) {
                statusPublisher.updateCaption(input = "", output = "")
            }
        }

        override fun onSessionEvent(event: JsonObject) = Unit

        override fun onUserNotice(level: String, message: String) {
            Log.w(TAG, "control_core_notice level=$level")
            if (level.equals("error", ignoreCase = true) && !stopRequested.get()) {
                endedWithError.set(true)
                statusPublisher.publish(
                    running = false,
                    phase = PhoneControlRuntimePhase.ERROR,
                    code = PhoneControlRuntimeCode.TRANSPORT_FAILED,
                    message = message.ifBlank { "Phone Control encountered a session error." },
                )
            }
        }

        override fun onSessionEnded(reason: String) {
            handleSessionEnded(reason)
        }
    }

    fun start(): Boolean {
        if (apiKey.isBlank()) {
            endedWithError.set(true)
            statusPublisher.publish(
                running = false,
                phase = PhoneControlRuntimePhase.ERROR,
                code = PhoneControlRuntimeCode.API_KEY_REQUIRED,
                message = "Add a Gemini API key before starting Phone Control.",
            )
            releaseResources()
            return false
        }
        if (!running.compareAndSet(false, true)) return true
        stopRequested.set(false)
        endedWithError.set(false)
        resourcesReleased.set(false)
        statusPublisher.publish(
            phase = PhoneControlRuntimePhase.STARTING,
            code = PhoneControlRuntimeCode.STARTING,
            message = "Starting microphone and agent session…",
        )
        val (hasShell, shellLabel) = runCatching(shellCapabilityProvider).getOrDefault(false to "")
        val config = ControlCoreSessionConfig.androidDefault(
            apiKey = apiKey.trim(),
            groqApiKey = groqApiKey.trim(),
            hasShell = hasShell,
            shellLabel = shellLabel,
            voiceOn = true,
            earOn = true,
            verboseLogging = verboseLogging,
            textDiagnosticsEnabled = textDiagnosticsEnabled,
            voiceName = voiceName.ifBlank { "Aoede" },
            uiLanguage = uiLanguage.ifBlank { "en" },
            userFolders = context?.applicationContext?.let(::resolveAndroidUserFolders).orEmpty(),
        )
        val callback = if (hostCallbackFactory != null) {
            hostCallbackFactory.invoke(orbUiSink, stageStateSink)
        } else {
            val host = buildAndroidControlCoreSessionHost(
                context = appContext,
                httpClient = httpClient,
                visualEvidenceEnabled = visualEvidenceEnabled::get,
                conversationSurfaceSuppressed = ::conversationSurfaceSuppressed,
                setupNoticeProvider = setupNoticeProvider,
                orbUiSink = orbUiSink,
                stageStateSink = stageStateSink,
                vetResolvedTarget = { reqJson ->
                    bridgeVetResolvedTarget(controlCoreBridge, sessionHandle::get, reqJson)
                },
                checkBatchPass = { reqJson ->
                    bridgeCheckBatchPass(controlCoreBridge, sessionHandle::get, reqJson)
                },
            )
            sessionHost = host
            host.dispatcher
        }
        val handle = runCatching { controlCoreBridge.startSession(config, callback) }
            .onFailure { error ->
                Log.e(TAG, "control_core_start accepted=false", error)
            }
            .getOrDefault(0L)
        if (handle == 0L) {
            endedWithError.set(true)
            statusPublisher.publish(
                running = false,
                phase = PhoneControlRuntimePhase.ERROR,
                code = PhoneControlRuntimeCode.CONFIGURATION_FAILED,
                message = "Could not start the shared Phone Control core.",
            )
            releaseResources()
            return false
        }
        sessionHandle.set(handle)
        transportReady.set(true)
        Log.i(TAG, "control_core_start accepted=true")
        statusPublisher.publish(
            phase = PhoneControlRuntimePhase.LISTENING,
            code = PhoneControlRuntimeCode.READY,
            message = "Ready for a voice command.",
        )
        if (enableMicrophoneCapture) {
            micJob = scope.launch { captureMicrophoneLoop() }
        }
        return true
    }

    fun stop() {
        stopRequested.set(true)
        running.set(false)
        val handle = sessionHandle.getAndSet(0L)
        if (handle != 0L) {
            runCatching { controlCoreBridge.userTakeover(handle, "pressed_stop") }
            runCatching { controlCoreBridge.stopSession(handle) }
        }
        Log.i(TAG, "control_core_stop requested=true")
        val job = micJob
        micJob = null
        stopAfterSessionJob(job, ::releaseResources)
    }

    fun submitUserInterfaceGoal(
        text: String,
        presentation: PhoneControlUiGoalPresentation =
            PhoneControlUiGoalPresentation.CONVERSATIONAL,
    ): Long? {
        val normalized = text.trim()
        val handle = sessionHandle.get()
        if (normalized.isEmpty() || handle == 0L || !running.get() || resourcesReleased.get()) {
            return null
        }
        val id = goalTracker.beginSubmission(presentation)
        runCatching { controlCoreBridge.submitGoal(handle, id, normalized) }
            .onFailure { error ->
                goalTracker.markSubmissionFailed(id)
                Log.e(TAG, "ui_goal_sent accepted=false", error)
                return null
            }
        Log.i(
            TAG,
            "ui_goal_sent id=$id presentation=${presentation.name.lowercase()} accepted=true",
        )
        return id
    }

    fun submitExternalGoal(text: String): Long? =
        submitUserInterfaceGoal(text, PhoneControlUiGoalPresentation.CONVERSATIONAL)

    fun userTakeover(reason: String) {
        val handle = sessionHandle.get()
        if (handle != 0L && running.get()) {
            runCatching { controlCoreBridge.userTakeover(handle, reason) }
        }
    }

    fun setSwitches(voiceOn: Boolean, earOn: Boolean) {
        val handle = sessionHandle.get()
        if (handle != 0L && running.get()) {
            runCatching { controlCoreBridge.setSwitches(handle, voiceOn, earOn) }
        }
    }

    fun requestProtectedCheckpointBoundary(goalId: Long): Boolean {
        if (goalId <= 0L || !running.get() || resourcesReleased.get()) return false
        while (true) {
            val current = protectedCheckpointGoalId.get()
            if (current == goalId) return true
            if (current != NO_PROTECTED_CHECKPOINT_GOAL) return false
            if (protectedCheckpointGoalId.compareAndSet(current, goalId)) break
        }
        val handle = sessionHandle.get()
        if (handle != 0L) {
            runCatching { controlCoreBridge.userTakeover(handle, "withdrawn") }
        }
        goalTracker.resolveForProtectedCheckpoint(goalId)
        protectedCheckpointGoalId.compareAndSet(goalId, NO_PROTECTED_CHECKPOINT_GOAL)
        return true
    }

    fun suspendVisualEvidence() {
        visualEvidenceEnabled.set(false)
        Log.i(TAG, "visual_evidence_suspended")
    }

    fun resumeVisualEvidence() {
        visualEvidenceEnabled.set(true)
        Log.i(TAG, "visual_evidence_resumed")
    }

    fun beginAuthoritySetupSession() {
        setupSession.begin()
    }

    fun finishAuthoritySetupSession(waitForAnnouncement: Boolean) {
        setupSession.finish(waitForAnnouncement)
        if (setupSession.consumeResetRequest()) {
            setupSession.observeFreshSession()
        }
    }

    fun authoritySetupAnnouncementFinished() {
        setupSession.observeAnnouncementFinished()
    }

    internal fun pushMicAudioSamples(samples: ShortArray) {
        if (samples.isEmpty() || !running.get() || !setupSession.inputAdmitted) return
        val handle = sessionHandle.get()
        if (handle == 0L) return
        controlCoreBridge.pushMicAudio(handle, encodePcm16Le(samples))
        audioFramesSent.incrementAndGet()
    }

    private fun handleOrbState(state: String, caption: String?, iconOverride: String?) {
        val normalized = state.trim().lowercase()
        Log.d(TAG, "control_core_orb_state state=$normalized")
        when (normalized) {
            "thinking", "working", "act", "do_steps", "run", "observe", "look", "navigate", "point", "scroll" -> {
                if (!conversationSurfaceSuppressed()) {
                    val label = if (normalized == "working") {
                        GeneratedPhoneControlContract.ORB_STATE_THINKING
                    } else {
                        normalized
                    }
                    statusPublisher.updateOrbPresentation(label, iconOverride)
                    statusPublisher.publish(
                        phase = PhoneControlRuntimePhase.WORKING,
                        code = PhoneControlRuntimeCode.WORKING,
                        message = caption?.takeIf(String::isNotBlank) ?: "Working on your request…",
                    )
                }
            }
            "speaking", "responding" -> {
                if (!conversationSurfaceSuppressed()) {
                    statusPublisher.updateOrbPresentation(
                        GeneratedPhoneControlContract.ORB_STATE_RESPONDING,
                        iconOverride,
                    )
                    statusPublisher.publish(
                        phase = PhoneControlRuntimePhase.FINALIZING,
                        code = PhoneControlRuntimeCode.FINALIZING,
                        message = caption?.takeIf(String::isNotBlank) ?: "Finishing the response…",
                    )
                }
            }
            "done", "idle", "listening" -> {
                if (!conversationSurfaceSuppressed()) {
                    val label = if (normalized == "done") {
                        GeneratedPhoneControlContract.ORB_STATE_DONE
                    } else {
                        GeneratedPhoneControlContract.ORB_STATE_IDLE
                    }
                    statusPublisher.updateOrbPresentation(label, iconOverride)
                    statusPublisher.publish(
                        phase = PhoneControlRuntimePhase.LISTENING,
                        code = PhoneControlRuntimeCode.READY,
                        message = caption?.takeIf(String::isNotBlank) ?: "Ready for a voice command.",
                    )
                }
            }
            "error" -> {
                if (!conversationSurfaceSuppressed()) {
                    statusPublisher.updateOrbPresentation(
                        GeneratedPhoneControlContract.ORB_STATE_ERROR,
                        iconOverride,
                    )
                }
            }
        }
    }

    private fun handleSessionEnded(reason: String) {
        Log.i(TAG, "control_core_session_ended ended=true")
        goalTracker.resolveActiveInterrupted()
        val wasRequested = stopRequested.get()
        sessionHandle.set(0L)
        running.set(false)
        transportReady.set(false)
        if (!wasRequested && reason != "ended") {
            endedWithError.set(true)
            statusPublisher.publish(
                running = false,
                phase = PhoneControlRuntimePhase.ERROR,
                code = PhoneControlRuntimeCode.TRANSPORT_FAILED,
                message = reason.ifBlank { "Phone Control session ended unexpectedly." },
            )
        }
        releaseResources()
    }

    private suspend fun captureMicrophoneLoop() {
        val audioCapture = AudioCaptureController(appContext, projectionConsentStore)
        Log.i(TAG, "microphone_capture_starting")
        var firstFrame = true
        var consecutiveFailures = 0
        while (currentCoroutineContext().isActive && running.get()) {
            try {
                audioCapture.open(
                    config = LiveSessionConfig(sourceMode = SourceMode.MIC),
                    onRms = { level ->
                        val visible = if (setupSession.inputAdmitted) level else 0f
                        statusPublisher.updateListeningLevel(visible)
                    },
                ).collect { samples ->
                    consecutiveFailures = 0
                    if (firstFrame) {
                        firstFrame = false
                        Log.i(TAG, "microphone_capture_started samples_per_frame=${samples.size}")
                    }
                    pushMicAudioSamples(samples)
                }
                if (currentCoroutineContext().isActive && running.get()) {
                    error("Microphone capture closed without cancellation.")
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Throwable) {
                consecutiveFailures += 1
                if (consecutiveFailures > MAX_CAPTURE_REOPEN_ATTEMPTS) {
                    endedWithError.set(true)
                    statusPublisher.publish(
                        running = false,
                        phase = PhoneControlRuntimePhase.ERROR,
                        code = PhoneControlRuntimeCode.MICROPHONE_FAILED,
                        message = "Phone Control could not keep the microphone open.",
                    )
                    stop()
                    return
                }
                val code = (error as? AudioCaptureReadException)?.diagnosticCode ?: "capture_closed"
                statusPublisher.updateListeningLevel(0f)
                Log.w(TAG, "microphone_capture_retry attempt=$consecutiveFailures code=$code")
                delay(MICROPHONE_REOPEN_DELAY_MS)
            }
        }
    }

    private fun conversationSurfaceSuppressed(): Boolean =
        goalTracker.isConversationSurfaceSuppressed()

    private fun releaseResources() {
        if (!resourcesReleased.compareAndSet(false, true)) return
        Log.i(
            TAG,
            "runtime_released requested=${stopRequested.get()} audio_frames=${audioFramesSent.get()}",
        )
        running.set(false)
        transportReady.set(false)
        val handle = sessionHandle.getAndSet(0L)
        if (handle != 0L) {
            runCatching { controlCoreBridge.stopSession(handle) }
        }
        val host = sessionHost
        sessionHost = null
        runCatching { host?.close() }
        runCatching { onHostClosed?.invoke() }
        runCatching { memoryTurnTracker.finalizeSession() }
        goalTracker.resolveActiveInterrupted()
        protectedCheckpointGoalId.set(NO_PROTECTED_CHECKPOINT_GOAL)
        scope.cancel()
        statusPublisher.clearListeningLevel()
        if (!endedWithError.get()) {
            statusPublisher.publishStopped()
        }
    }

    private companion object {
        const val TAG = "SGTPhoneControl"
        const val NO_PROTECTED_CHECKPOINT_GOAL = -1L
        const val MAX_CAPTURE_REOPEN_ATTEMPTS = 4
        const val MICROPHONE_REOPEN_DELAY_MS = 500L
    }
}
