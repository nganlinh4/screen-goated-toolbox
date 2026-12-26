package dev.screengoated.toolbox.mobile.phonecontrol.runtime

import dev.screengoated.toolbox.mobile.phonecontrol.core.AndroidHostStage
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreBridge
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreHostCallback
import dev.screengoated.toolbox.mobile.phonecontrol.core.ControlCoreSessionConfig
import dev.screengoated.toolbox.mobile.phonecontrol.core.OrbAudioUiSink
import dev.screengoated.toolbox.mobile.phonecontrol.core.StageStateSink
import dev.screengoated.toolbox.mobile.phonecontrol.memory.PhoneControlMemoryRepository
import dev.screengoated.toolbox.mobile.storage.ProjectionConsentStore
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.serialization.json.JsonObject
import okhttp3.OkHttpClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class PhoneControlGoalCorrelationTest {

    @get:Rule
    val tempDir = TemporaryFolder()

    @Test
    fun stageParsesNumericAndNullGoalIdWithoutCoercingStrings() {
        val seen = CopyOnWriteArrayList<Triple<Long?, String, String>>()
        val stage = AndroidHostStage(
            sink = object : StageStateSink {
                override fun onCaption(input: String?, output: String?) = Unit
                override fun onResult(summary: String?, payload: JsonObject) = Unit
                override fun onJobState(label: String?, active: Boolean) = Unit
                override fun onWatching(watching: Boolean) = Unit
                override fun onClear(ids: List<String>) = Unit
                override fun onSessionEvent(event: JsonObject) = Unit
                override fun onUserNotice(level: String, message: String) = Unit
                override fun onTaskFinished(goalId: Long?, status: String, summary: String) {
                    seen += Triple(goalId, status, summary)
                }
            },
        )
        try {
            stage.handleEvent(
                "runtime.task_finished",
                """{"goal_id":7,"status":"done","summary":"ok"}""".toByteArray(),
            )
            stage.handleEvent(
                "runtime.task_finished",
                """{"goal_id":null,"status":"done","summary":"voice"}""".toByteArray(),
            )
            stage.handleEvent(
                "runtime.task_finished",
                """{"goal_id":"9","status":"done","summary":"bad-type"}""".toByteArray(),
            )
            assertEquals(
                listOf(
                    Triple(7L, "done", "ok"),
                    Triple(null, "done", "voice"),
                    Triple(null, "done", "bad-type"),
                ),
                seen.toList(),
            )
        } finally {
            stage.close()
        }
    }

    @Test
    fun overlappingSubmissionsDelayedCompletionAndVoiceWorkPreserveNewerGoalPresentation() {
        val bridge = RecordingGoalBridge()
        val completions = CopyOnWriteArrayList<PhoneControlUiGoalCompletion>()
        val snapshots = CopyOnWriteArrayList<PhoneControlRuntimeSnapshot>()
        lateinit var orbSink: OrbAudioUiSink
        lateinit var stageSink: StageStateSink
        val runtime = createRuntime(bridge, snapshots, completions) { orb, stage ->
            orbSink = orb
            stageSink = stage
        }
        assertTrue(runtime.start())

        val goal1 = runtime.submitExternalGoal("First")!!
        val goal2 = runtime.submitUserInterfaceGoal("Second", PhoneControlUiGoalPresentation.SILENT)!!
        assertEquals(listOf(goal1 to "First", goal2 to "Second"), bridge.submittedGoals.toList())
        // Goal 1 was superseded and resolved INTERRUPTED exactly once.
        assertEquals(
            listOf(PhoneControlUiGoalCompletion(goal1, PhoneControlUiGoalOutcome.INTERRUPTED)),
            completions.toList(),
        )

        // Delayed completion for goal 1 must NOT interrupt or un-suppress silent goal 2.
        stageSink.onTaskFinished(goal1, "stopped", "superseded")
        assertEquals(1, completions.size)
        val beforeSuppressedEvents = snapshots.size
        orbSink.onOrbState("thinking", "Should stay hidden", null)
        stageSink.onCaption("hidden", "hidden")
        assertEquals(beforeSuppressedEvents, snapshots.size)

        // Unrelated voice task (goalId = null) must NOT disturb silent goal 2.
        stageSink.onTaskFinished(null, "done", "voice action")
        assertEquals(1, completions.size)
        orbSink.onOrbState("working", "Still hidden", null)
        assertEquals(beforeSuppressedEvents, snapshots.size)

        // Goal 2's own completion resolves COMPLETED exactly once.
        stageSink.onTaskFinished(goal2, "done", "finished second")
        assertEquals(
            listOf(
                PhoneControlUiGoalCompletion(goal1, PhoneControlUiGoalOutcome.INTERRUPTED),
                PhoneControlUiGoalCompletion(goal2, PhoneControlUiGoalOutcome.COMPLETED),
            ),
            completions.toList(),
        )

        // Duplicate late callback for goal 2 emits nothing more.
        stageSink.onTaskFinished(goal2, "stopped", "late")
        assertEquals(2, completions.size)
        runtime.stop()
    }

    @Test
    fun teardownAndSessionEndResolveActiveGoalExactlyOnceEvenWithLateCallback() {
        val bridge = RecordingGoalBridge()
        val completions = CopyOnWriteArrayList<PhoneControlUiGoalCompletion>()
        lateinit var stageSink: StageStateSink
        val runtime = createRuntime(bridge, CopyOnWriteArrayList(), completions) { _, stage ->
            stageSink = stage
        }
        assertTrue(runtime.start())

        val activeId = runtime.submitExternalGoal("Work")
        assertNotNull(activeId)
        stageSink.onSessionEnded("ended")
        stageSink.onTaskFinished(activeId, "done", "late completion")
        runtime.stop()
        assertEquals(
            listOf(PhoneControlUiGoalCompletion(activeId!!, PhoneControlUiGoalOutcome.INTERRUPTED)),
            completions.toList(),
        )
    }

    private fun createRuntime(
        bridge: ControlCoreBridge,
        snapshots: MutableList<PhoneControlRuntimeSnapshot>,
        completions: MutableList<PhoneControlUiGoalCompletion>,
        captureSinks: (OrbAudioUiSink, StageStateSink) -> Unit,
    ): PhoneControlRuntime = PhoneControlRuntime(
        context = null,
        httpClient = OkHttpClient(),
        projectionConsentStore = ProjectionConsentStore(),
        apiKey = "test-key",
        voiceName = "Aoede",
        memoryRepository = PhoneControlMemoryRepository(File(tempDir.root, "memory")),
        observer = PhoneControlRuntimeObserver { snapshots += it },
        controlCoreBridge = bridge,
        hostCallbackFactory = { orb, stage ->
            captureSinks(orb, stage)
            object : ControlCoreHostCallback {
                override fun callHost(op: String, requestJson: ByteArray, binaryArg: ByteArray?): ByteArray =
                    """{"ok":true,"result":null}""".toByteArray()
                override fun emitEvent(op: String, payload: ByteArray) = Unit
            }
        },
        enableMicrophoneCapture = false,
        onUserInterfaceGoalFinished = completions::add,
    )

    private class RecordingGoalBridge : ControlCoreBridge {
        val submittedGoals = CopyOnWriteArrayList<Pair<Long, String>>()
        @Volatile
        private var running = false
        override fun protocolVersion(): Int = 1
        override fun startSession(config: ControlCoreSessionConfig, hostCallback: ControlCoreHostCallback): Long {
            running = true
            return 9L
        }
        override fun pushMicAudio(handle: Long, pcm16Le: ByteArray) = Unit
        override fun submitText(handle: Long, text: String) {
            submittedGoals += -1L to text
        }
        override fun submitGoal(handle: Long, goalId: Long, text: String) {
            submittedGoals += goalId to text
        }
        override fun userTakeover(handle: Long, reason: String) = Unit
        override fun setSwitches(handle: Long, voiceOn: Boolean, earOn: Boolean) = Unit
        override fun stopSession(handle: Long) {
            running = false
        }
        override fun isRunning(handle: Long): Boolean = running
        override fun vetResolvedTarget(handle: Long, requestJson: ByteArray): ByteArray =
            """{"ok":true,"result":{"kind":"allowed"}}""".toByteArray()
    }
}
