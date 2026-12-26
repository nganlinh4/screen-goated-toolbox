package dev.screengoated.toolbox.mobile.phonecontrol.runtime

import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreBridge
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreHostCallback
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreSessionConfig
import dev.screengoated.toolbox.mobile.phonecontrol.core.OrbAudioUiSink
import dev.screengoated.toolbox.mobile.phonecontrol.core.StageStateSink
import dev.screengoated.toolbox.mobile.phonecontrol.memory.PhoneControlMemoryRepository
import dev.screengoated.toolbox.mobile.storage.ProjectionConsentStore
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import okhttp3.OkHttpClient
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class PhoneControlRuntimeCoreBridgeTest {

    @get:Rule
    val tempDir = TemporaryFolder()

    @Test
    fun startsSharedCoreWithGeneratedCatalogAndShellCapabilityAndApiKeys() {
        val bridge = FakeControlCoreBridge()
        val snapshots = CopyOnWriteArrayList<PhoneControlRuntimeSnapshot>()
        val runtime = createRuntime(
            bridge = bridge,
            apiKey = "gemini-key-123",
            groqApiKey = "groq-key-456",
            shellCapability = true to "shizuku_shell",
            snapshots = snapshots,
        )

        assertTrue(runtime.start())
        val cfg = bridge.startedConfig
        assertNotNull(cfg)
        assertEquals("gemini-key-123", cfg!!.apiKeys["google"])
        assertEquals("groq-key-456", cfg.apiKeys["groq"])
        assertEquals("android", cfg.capabilities.platform)
        assertTrue(cfg.capabilities.hasShell)
        assertEquals("shizuku_shell", cfg.capabilities.shellLabel)
        assertTrue(cfg.catalog.liveApiModel.isNotBlank())
        assertTrue(cfg.catalog.working.isNotEmpty())
        assertTrue(snapshots.any { it.phase == PhoneControlRuntimePhase.LISTENING && it.code == PhoneControlRuntimeCode.READY })

        runtime.stop()
        assertEquals(listOf("pressed_stop"), bridge.takeovers)
        assertEquals(listOf(42L), bridge.stoppedHandles)
        assertTrue(snapshots.last().phase == PhoneControlRuntimePhase.STOPPED)
    }

    @Test
    fun forwardsMicPcm16LeAndRespectsSetupAnnouncementGate() {
        val bridge = FakeControlCoreBridge()
        val runtime = createRuntime(bridge = bridge)
        assertTrue(runtime.start())

        runtime.pushMicAudioSamples(shortArrayOf(0x0102, -1))
        assertEquals(1, bridge.audioChunks.size)
        assertArrayEquals(byteArrayOf(0x02, 0x01, 0xFF.toByte(), 0xFF.toByte()), bridge.audioChunks[0])

        // During authority setup voice announcements, mic PCM must stay local.
        runtime.beginAuthoritySetupSession()
        runtime.pushMicAudioSamples(shortArrayOf(100, 200))
        assertEquals(1, bridge.audioChunks.size)

        runtime.finishAuthoritySetupSession(waitForAnnouncement = true)
        runtime.pushMicAudioSamples(shortArrayOf(300, 400))
        assertEquals(1, bridge.audioChunks.size)

        runtime.authoritySetupAnnouncementFinished()
        runtime.pushMicAudioSamples(shortArrayOf(500))
        assertEquals(2, bridge.audioChunks.size)
        runtime.stop()
    }

    @Test
    fun submitsExternalAndSilentGoalsAndHandlesOrbEventsAndCheckpointBoundary() {
        val bridge = FakeControlCoreBridge()
        val completions = CopyOnWriteArrayList<PhoneControlUiGoalCompletion>()
        val snapshots = CopyOnWriteArrayList<PhoneControlRuntimeSnapshot>()
        lateinit var orbSink: OrbAudioUiSink
        lateinit var stageSink: StageStateSink
        val memoryRepo = PhoneControlMemoryRepository(File(tempDir.root, "memory"))
        val runtime = createRuntime(
            bridge = bridge,
            memoryRepository = memoryRepo,
            snapshots = snapshots,
            captureSinks = { orb, stage ->
                orbSink = orb
                stageSink = stage
            },
            onGoalFinished = completions::add,
        )
        assertTrue(runtime.start())

        val externalId = runtime.submitExternalGoal("Open Settings")
        assertNotNull(externalId)
        assertEquals(listOf(externalId!! to "Open Settings"), bridge.submittedGoals)

        orbSink.onOrbState("thinking", "Thinking", null)
        assertTrue(snapshots.any { it.phase == PhoneControlRuntimePhase.WORKING })
        stageSink.onCaption(input = "Open Settings", output = "Opening Settings now.")
        assertTrue(snapshots.any { it.outputCaption == "Opening Settings now." })
        // C9: orb returning to idle/listening must NOT prematurely complete the goal.
        orbSink.onOrbState("listening", null, null)
        assertTrue(completions.none { it.id == externalId })
        // Structured task_finished event DOES complete the goal.
        stageSink.onTaskFinished(externalId, "done", "done; opened Settings")
        assertTrue(completions.any { it.id == externalId && it.outcome == PhoneControlUiGoalOutcome.COMPLETED })

        // Silent authority setup goals suppress conversation surface updates AND memory recording.
        val silentId = runtime.submitUserInterfaceGoal("Navigate setup", PhoneControlUiGoalPresentation.SILENT)
        assertNotNull(silentId)
        val beforeCount = snapshots.size
        orbSink.onOrbState("thinking", "Hidden", null)
        stageSink.onCaption(input = "hidden", output = "hidden")
        assertEquals(beforeCount, snapshots.size)

        assertTrue(runtime.requestProtectedCheckpointBoundary(silentId!!))
        assertEquals(listOf("withdrawn"), bridge.takeovers)
        assertTrue(
            completions.any {
                it.id == silentId && it.outcome == PhoneControlUiGoalOutcome.PROTECTED_CHECKPOINT
            },
        )
        // C8: natural end_session ("ended") publishes STOPPED instead of leaving orb ready.
        stageSink.onSessionEnded("ended")
        assertEquals(PhoneControlRuntimePhase.STOPPED, snapshots.last().phase)
        assertFalse(snapshots.last().running)
        // C10: non-silent conversation turn was finalized in memory; silent turn was not.
        val sessions = memoryRepo.list()
        assertEquals(1, sessions.size)
        val stored = requireNotNull(memoryRepo.get(sessions.single().sessionId))
        assertEquals(listOf("Open Settings", "Opening Settings now."), stored.records.map { it.text })
    }

    @Test
    fun failedTaskFinishedReportsInterruptedOutcome() {
        val bridge = FakeControlCoreBridge()
        val completions = CopyOnWriteArrayList<PhoneControlUiGoalCompletion>()
        lateinit var stageSink: StageStateSink
        val runtime = createRuntime(
            bridge = bridge,
            captureSinks = { _, stage -> stageSink = stage },
            onGoalFinished = completions::add,
        )
        assertTrue(runtime.start())
        val goalId = runtime.submitExternalGoal("Check storage")!!
        stageSink.onTaskFinished(goalId, "problem", "storage unavailable")
        assertTrue(completions.any { it.id == goalId && it.outcome == PhoneControlUiGoalOutcome.INTERRUPTED })
        runtime.stop()
    }

    @Test
    fun rejectsBlankApiKeyAndHandlesNativeStartFailure() {
        val blankBridge = FakeControlCoreBridge()
        val blankSnapshots = CopyOnWriteArrayList<PhoneControlRuntimeSnapshot>()
        val blankRuntime = createRuntime(bridge = blankBridge, apiKey = "   ", snapshots = blankSnapshots)
        assertFalse(blankRuntime.start())
        assertNull(blankBridge.startedConfig)
        assertEquals(PhoneControlRuntimeCode.API_KEY_REQUIRED, blankSnapshots.last().code)

        val failBridge = FakeControlCoreBridge(startHandle = 0L)
        val failSnapshots = CopyOnWriteArrayList<PhoneControlRuntimeSnapshot>()
        val failRuntime = createRuntime(bridge = failBridge, snapshots = failSnapshots)
        assertFalse(failRuntime.start())
        assertEquals(PhoneControlRuntimeCode.CONFIGURATION_FAILED, failSnapshots.last().code)
    }

    private fun createRuntime(
        bridge: FakeControlCoreBridge,
        apiKey: String = "gemini-key",
        groqApiKey: String = "",
        shellCapability: Pair<Boolean, String> = false to "",
        snapshots: MutableList<PhoneControlRuntimeSnapshot> = CopyOnWriteArrayList(),
        memoryRepository: PhoneControlMemoryRepository = PhoneControlMemoryRepository(File(tempDir.root, "memory")),
        captureSinks: ((OrbAudioUiSink, StageStateSink) -> Unit)? = null,
        onGoalFinished: (PhoneControlUiGoalCompletion) -> Unit = {},
    ): PhoneControlRuntime {
        return PhoneControlRuntime(
            context = null,
            httpClient = OkHttpClient(),
            projectionConsentStore = ProjectionConsentStore(),
            apiKey = apiKey,
            groqApiKey = groqApiKey,
            voiceName = "Aoede",
            memoryRepository = memoryRepository,
            observer = PhoneControlRuntimeObserver { snapshots += it },
            shellCapabilityProvider = { shellCapability },
            controlCoreBridge = bridge,
            hostCallbackFactory = { orb, stage ->
                captureSinks?.invoke(orb, stage)
                object : ControlCoreHostCallback {
                    override fun callHost(op: String, requestJson: ByteArray, binaryArg: ByteArray?): ByteArray =
                        """{"ok":true,"result":null}""".toByteArray()
                    override fun emitEvent(op: String, payload: ByteArray) = Unit
                }
            },
            enableMicrophoneCapture = false,
            onUserInterfaceGoalFinished = onGoalFinished,
        )
    }

    private class FakeControlCoreBridge(
        private val startHandle: Long = 42L,
    ) : ControlCoreBridge {
        var startedConfig: ControlCoreSessionConfig? = null
        val audioChunks = CopyOnWriteArrayList<ByteArray>()
        val submittedTexts = CopyOnWriteArrayList<String>()
        val submittedGoals = CopyOnWriteArrayList<Pair<Long, String>>()
        val takeovers = CopyOnWriteArrayList<String>()
        val stoppedHandles = CopyOnWriteArrayList<Long>()
        val switches = CopyOnWriteArrayList<Pair<Boolean, Boolean>>()
        @Volatile
        var running = false

        override fun protocolVersion(): Int = 1
        override fun startSession(config: ControlCoreSessionConfig, hostCallback: ControlCoreHostCallback): Long {
            startedConfig = config
            running = startHandle != 0L
            return startHandle
        }
        override fun pushMicAudio(handle: Long, pcm16Le: ByteArray) { audioChunks += pcm16Le }
        override fun submitText(handle: Long, text: String) { submittedTexts += text }
        override fun submitGoal(handle: Long, goalId: Long, text: String) { submittedGoals += goalId to text }
        override fun userTakeover(handle: Long, reason: String) { takeovers += reason }
        override fun setSwitches(handle: Long, voiceOn: Boolean, earOn: Boolean) { switches += voiceOn to earOn }
        override fun stopSession(handle: Long) { stoppedHandles += handle; running = false }
        override fun isRunning(handle: Long): Boolean = running
        override fun vetResolvedTarget(handle: Long, requestJson: ByteArray): ByteArray =
            """{"ok":true,"result":{"kind":"allowed"}}""".toByteArray(Charsets.UTF_8)
    }
}
