package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlOperationId
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

/**
 * Coordinates Android execution for `hands.*` host calls from Rust Control core.
 *
 * Enforces hard boundaries (protected checkpoints, password redaction, unsafe URI
 * refusal, `rejected_targets` exclusion, `hands.note_shown` tracking,
 * post-resolution target vetting, `inputHeld` pausing, and instant job cancellation)
 * with zero confirmation prompts.
 */
internal class AndroidHostHands(
    internal val eyes: AndroidHostEyes,
    internal val platform: HandsPlatform,
    private val vetResolvedTarget: (ByteArray) -> ResolvedTargetVetOutcome = {
        ResolvedTargetVetOutcome.Unavailable("target vetting bridge unavailable")
    },
    private val checkBatchPass: (ByteArray) -> BatchPassCheckOutcome = {
        BatchPassCheckOutcome.Unchecked("batch pass check bridge unavailable")
    },
    private val onBatchProgress: (JsonObject) -> Unit = {},
) {
    private data class OwnerGuard(val jobGeneration: Long?, val startLocalEpoch: Long)

    private val retireLock = Any()
    private val turnSeq = AtomicLong(1L)
    private val execSeq = AtomicLong(1L)
    private val retiredGeneration = AtomicLong(0L)
    private var taskStartGeneration = 0L
    private val highestDispatchedGen = AtomicLong(0L)
    private val localRetireEpoch = AtomicLong(0L)
    private val inputHeld = AtomicBoolean(false)
    private val takenOverReason = AtomicReference<String?>(null)
    private val batchProgressText = AtomicReference<String?>(null)
    private val lastShownView = AtomicReference<CoreView?>(null)
    private val lastShownVisualRevision = AtomicReference<Long?>(null)
    private val activeOwners = ConcurrentHashMap<String, PhoneControlEffectOwner>()
    private val activeJobs = ConcurrentHashMap<String, Job>()
    private val ownerGuard = ConcurrentHashMap<PhoneControlEffectOwner, OwnerGuard>()
    private val actions = AndroidHostHandsActions(
        eyes = eyes,
        platform = platform,
        isCancelled = ::isCancelled,
        isInputHeld = inputHeld::get,
        currentScreenProvider = { lastShownView.get()?.screen ?: eyes.lastScreen() ?: eyes.activeScreen() },
        vetResolvedTarget = vetResolvedTarget,
        checkBatchPass = checkBatchPass,
    ) { progress ->
        batchProgressText.set(progress)
        progress?.let { text -> onBatchProgress(buildJsonObject { put("progress", text) }) }
    }
    private val system = AndroidHostHandsSystem(eyes, platform, isInputHeld = inputHeld::get)

    fun handleEvent(op: String, payload: ByteArray) {
        if (op != "hands.note_shown") return
        val root = runCatching {
            controlCoreJson.parseToJsonElement(payload.toString(Charsets.UTF_8)).jsonObjectOrNull()
        }.getOrNull() ?: return
        val viewEl = root["view"].nonNullOrNull()
        if (viewEl == null) {
            lastShownView.set(null)
            lastShownVisualRevision.set(null)
            return
        }
        val view = runCatching {
            controlCoreJson.decodeFromJsonElement(CoreView.serializer(), viewEl)
        }.getOrNull()
        lastShownView.set(view)
        lastShownVisualRevision.set(if (view != null) eyes.lastVisualRevision() else null)
    }

    internal fun lastShown(): CoreView? = lastShownView.get()

    internal fun isInputHeld(): Boolean = inputHeld.get()

    internal fun activeJobCount(): Int = activeJobs.size

    fun handleCall(op: String, request: JsonObject): JsonElement = when (op) {
        "hands.execute" -> execute(request)
        "hands.retire" -> {
            val reason = request.stringField("reason") ?: "withdrawn"
            val retiredGen = request.strictLongField("generation") ?: request.longField("generation")
            retire(reason, retiredGen)
            buildJsonObject {
                put("retired", true)
                put("reason", reason)
                put("generation", retiredGeneration.get())
            }
        }
        "hands.begin_task" -> {
            synchronized(retireLock) {
                taskStartGeneration = retiredGeneration.get()
                takenOverReason.set(null)
            }
            batchProgressText.set(null)
            buildJsonObject { put("begun", true) }
        }
        "hands.hold_input" -> {
            val held = request.booleanField("held") ?: false
            inputHeld.set(held)
            buildJsonObject { put("held", held) }
        }
        "hands.taken_over" -> buildJsonObject {
            takenOverReason.get()?.let { put("reason", it) }
        }
        "hands.batch_progress" -> {
            val progress = batchProgressText.get()
            buildJsonObject {
                if (!progress.isNullOrBlank()) put("progress", progress)
            }
        }
        else -> throw IllegalArgumentException("Unsupported hands op: $op")
    }

    fun retire(reason: String, retiredGen: Long? = null) {
        val ownersToCancel: List<PhoneControlEffectOwner>
        val jobsToCancel: List<Job>
        synchronized(retireLock) {
            val prevGen = retiredGeneration.get()
            val cancelAll = retiredGen == null
            if (retiredGen != null && (retiredGen <= prevGen || retiredGen <= taskStartGeneration)) {
                return
            }
            val targetGen = if (retiredGen != null) {
                retiredGen
            } else {
                localRetireEpoch.incrementAndGet()
                maxOf(prevGen, highestDispatchedGen.get())
            }
            takenOverReason.compareAndSet(null, reason)
            retiredGeneration.set(targetGen)
            val matchedExecIds = activeOwners.entries
                .filter { (_, owner) ->
                    cancelAll || ownerGuard[owner]?.jobGeneration?.let { it <= targetGen } != false
                }
                .map { it.key }
            ownersToCancel = matchedExecIds.mapNotNull { execId ->
                activeOwners.remove(execId)?.also { ownerGuard.remove(it) }
            }
            jobsToCancel = matchedExecIds.mapNotNull { execId -> activeJobs.remove(execId) }
        }
        ownersToCancel.forEach { owner -> runCatching { owner.requestCancellation() } }
        jobsToCancel.forEach { job -> runCatching { job.cancel() } }
    }

    private fun isOwnerActive(owner: PhoneControlEffectOwner): Boolean {
        if (owner.isCancellationRequested) return false
        val guard = ownerGuard[owner] ?: return false
        if (guard.jobGeneration != null && guard.jobGeneration <= retiredGeneration.get()) return false
        return guard.startLocalEpoch == localRetireEpoch.get()
    }

    private fun isCancelled(owner: PhoneControlEffectOwner): Boolean = !isOwnerActive(owner)

    private fun stoppedReport(callId: String, tool: String): JsonElement = encodeReport(
        CoreReport(
            call = callId,
            tool = tool,
            answer = coreAnswer(
                finishedSteps = 0,
                of = 1,
                stoppedBecause = takenOverReason.get() ?: "withdrawn",
            ),
        ),
    )

    private fun execute(request: JsonObject): JsonElement {
        val callId = request.stringField("call") ?: "call-${turnSeq.get()}"
        val tool = request.stringField("tool") ?: "act"
        if (!platform.modelToolsAllowed()) {
            return encodeReport(
                CoreReport(
                    call = callId,
                    tool = tool,
                    answer = coreAnswer(
                        finishedSteps = 0,
                        of = 1,
                        problem = "An OS-owned protected setup checkpoint is active.",
                    ) {
                        put("code", "os_owned_confirmation")
                    },
                ),
            )
        }
        val jobGeneration = request.strictLongField("generation") ?: request.longField("generation")
        val turn = turnSeq.getAndIncrement()
        val execId = "$callId#${execSeq.getAndIncrement()}"
        val owner = PhoneControlEffectOwner(PhoneControlOperationId(turn, 1L, execId))
        synchronized(retireLock) {
            if (jobGeneration != null) {
                if (jobGeneration <= retiredGeneration.get()) {
                    return stoppedReport(callId, tool)
                }
                highestDispatchedGen.accumulateAndGet(jobGeneration, ::maxOf)
            }
            ownerGuard[owner] = OwnerGuard(jobGeneration, localRetireEpoch.get())
            activeOwners[execId] = owner
        }
        val rejected = parseRejectedTargets(request["rejected_targets"])
        return try {
            runBlocking {
                coroutineScope {
                    var resultReport: CoreReport? = null
                    val job = launch(owner) {
                        if (!isOwnerActive(owner)) throw CancellationException("retired")
                        val lastShown = lastShownView.get()
                        val fromUrl = lastShown?.snapshot?.url
                            ?: if (isOwnerActive(owner)) runCatching { eyes.look().snapshot.url }.getOrNull() else null
                        if (!isOwnerActive(owner)) throw CancellationException("retired")
                        resultReport = dispatchWork(callId, tool, request, owner, rejected, fromUrl, lastShown)
                    }
                    val shouldCancel = synchronized(retireLock) {
                        if (isOwnerActive(owner)) {
                            activeJobs[execId] = job
                            false
                        } else {
                            true
                        }
                    }
                    if (shouldCancel) job.cancel()
                    job.join()
                    if (job.isCancelled || !isOwnerActive(owner) || resultReport == null) {
                        throw CancellationException("retired")
                    }
                    encodeReport(checkNotNull(resultReport))
                }
            }
        } catch (_: CancellationException) {
            stoppedReport(callId, tool)
        } finally {
            synchronized(retireLock) {
                activeOwners.remove(execId, owner)
                activeJobs.remove(execId)
                ownerGuard.remove(owner)
            }
        }
    }

    private suspend fun dispatchWork(
        callId: String,
        tool: String,
        request: JsonObject,
        owner: PhoneControlEffectOwner,
        rejected: List<CoreRejectedTarget>,
        fromUrl: String?,
        lastShown: CoreView?,
    ): CoreReport {
        val rawWork = request["work"].jsonObjectOrNull() ?: request
        val (kind, work) = unwrapWorkEnvelope(rawWork, tool)
        val execContext = ActionExecutionContext(
            goal = request.stringField("goal").orEmpty(),
            frontTitle = lastShown?.frontTitle.orEmpty(),
            fromUrl = fromUrl,
            rejected = rejected,
            preVetAnswered = request.booleanField("pre_vet_answered") ?: false,
            changesState = request.booleanField("changes_state") ?: false,
            resolvedDoubted = request.booleanField("resolved_doubted") ?: false,
            lastShown = lastShown,
            expectedVisualRevision = lastShownVisualRevision.get() ?: eyes.lastVisualRevision(),
        )
        val resolvedTargets = mutableListOf<CoreResolvedTargetInfo>()
        var newTab = false
        var directView: CoreView? = null
        val guardCheck: () -> Boolean = { isOwnerActive(owner) }
        val answer: JsonElement = when (kind) {
            "steps", "act", "do_steps" -> {
                val plan = work["plan"].jsonObjectOrNull() ?: work
                val steps = plan["steps"].jsonArrayOrNull() ?: JsonArray(emptyList())
                val planApp = plan.stringField("app")?.trim()?.takeIf(String::isNotEmpty)
                    ?: request.stringField("app")?.trim()?.takeIf(String::isNotEmpty)
                val result = actions.executeSteps(steps, owner, execContext.copy(expectedApp = planApp), resolvedTargets)
                newTab = result.newTab
                result.body
            }
            "batch" -> {
                val batch = work["batch"].jsonObjectOrNull() ?: work
                val batchApp = batch.stringField("app")?.trim()?.takeIf(String::isNotEmpty)
                    ?: request.stringField("app")?.trim()?.takeIf(String::isNotEmpty)
                val result = actions.executeBatch(batch, owner, execContext.copy(expectedApp = batchApp), resolvedTargets)
                newTab = result.newTab
                result.body
            }
            "program", "run_program" -> {
                val req = work["request"].jsonObjectOrNull() ?: work
                val source = req.stringField("source") ?: req.stringField("command").orEmpty()
                val timeoutMs = req.longField("timeout_ms") ?: DEFAULT_PROGRAM_TIMEOUT_MS
                system.executeProgram(source, timeoutMs, owner, guardCheck)
            }
            "open_url" -> {
                val res = system.executeOpenUrl(work.stringField("url").orEmpty(), guardCheck, owner)
                val ok = res.isCoreDone()
                val provider = res.stringField("provider")
                if (ok && provider != "browser_cdp") newTab = true
                res
            }
            "read" -> {
                val passage = work["passage"].jsonObjectOrNull() ?: work
                system.executeRead(
                    passage.stringField("query"),
                    passage.intField("from") ?: 0,
                    passage.stringField("path"),
                    guardCheck,
                )
            }
            "look" -> {
                if (!guardCheck()) throw CancellationException("retired")
                val req = work["request"].jsonObjectOrNull() ?: work
                val requestedScreen = req.intField("screen")
                val areaBox = req["area"].jsonArrayOrNull() ?: req["box_norm"].jsonArrayOrNull()
                val name = req.stringField("name").orEmpty()
                val lookOutcome = executeLook(requestedScreen, areaBox, name)
                directView = lookOutcome.view
                lookOutcome.answer
            }
            "system" -> {
                val req = work["request"].jsonObjectOrNull() ?: work
                system.executeSystem(
                    req.stringField("action") ?: req.stringField("request").orEmpty(),
                    req["args"].jsonObjectOrNull() ?: req,
                    owner,
                    guardCheck,
                )
            }
            "playback" -> {
                val player = work.stringField("player")?.trim()?.takeIf(String::isNotEmpty)
                val rawAction = work["action"].nonNullOrNull()
                when (rawAction) {
                    is JsonObject -> {
                        val setVolume = rawAction.intField("set_volume")
                        if (setVolume != null) {
                            system.executePlayback("set_volume", player, setVolume, guardCheck, owner)
                        } else {
                            system.executePlayback(
                                rawAction.stringField("action") ?: "status",
                                player ?: rawAction.stringField("player")?.trim()?.takeIf(String::isNotEmpty),
                                rawAction.intField("level") ?: rawAction.intField("volume"),
                                guardCheck,
                                owner,
                            )
                        }
                    }
                    is JsonPrimitive -> system.executePlayback(
                        rawAction.contentOrNull ?: "status",
                        player,
                        work.intField("level") ?: work.intField("volume"),
                        guardCheck,
                        owner,
                    )
                    else -> system.executePlayback(
                        "status",
                        player,
                        work.intField("level") ?: work.intField("volume"),
                        guardCheck,
                        owner,
                    )
                }
            }
            "native" -> system.executeNative(work["calls"].jsonArrayOrNull() ?: JsonArray(emptyList()), owner, guardCheck)
            else -> coreAnswer(
                finishedSteps = 0,
                of = 1,
                problem = "Unsupported work kind '$kind'.",
            ) {
                put("code", "unsupported_work")
            }
        }
        val attachView = request.booleanField("include_view") ?: (kind in VIEW_WORK_KINDS)
        val afterView = directView ?: if (attachView && !isCancelled(owner)) {
            runCatching { eyes.look() }.getOrNull()
        } else {
            null
        }
        return CoreReport(
            call = callId,
            tool = tool,
            answer = answer,
            view = afterView,
            resolvedTargets = resolvedTargets,
            fromUrl = fromUrl,
            toUrl = afterView?.snapshot?.url,
            newTab = newTab,
        )
    }

    private suspend fun executeLook(
        requestedScreen: Int?,
        areaBox: JsonArray?,
        name: String,
    ): LookOutcome {
        val fullView = runCatching { eyes.look(requestedScreen) }.getOrNull()
            ?: return LookOutcome(
                answer = coreAnswer(
                    finishedSteps = 0,
                    of = 1,
                    problem = "Could not capture the screen.",
                ) {
                    put("code", "capture_failed")
                },
                view = null,
            )
        if (areaBox == null) {
            return LookOutcome(
                answer = coreAnswer(
                    finishedSteps = 1,
                    of = 1,
                    notes = if (name.isNotBlank()) listOf("looked at $name") else emptyList(),
                ),
                view = fullView,
            )
        }
        val zoomResult = runCatching {
            eyes.handleCall(
                "eyes.zoom",
                buildJsonObject {
                    put("box_norm", areaBox)
                    requestedScreen?.let { put("screen", it) }
                },
            ).jsonObjectOrNull()
        }.getOrNull()
        val croppedB64 = zoomResult?.stringField("jpeg_b64").orEmpty()
        if (croppedB64.isEmpty()) {
            return LookOutcome(
                answer = coreAnswer(
                    finishedSteps = 0,
                    of = 1,
                    problem = "Could not zoom into the requested region.",
                ) {
                    put("code", "zoom_failed")
                },
                view = null,
            )
        }
        val zoomedLabel = if (name.isNotBlank()) "zoomed into $name" else "zoomed into requested area"
        val zoomedView = fullView.copy(
            jpegB64 = croppedB64,
            glanceB64 = "",
        )
        return LookOutcome(
            answer = coreAnswer(
                finishedSteps = 1,
                of = 1,
                notes = listOf(zoomedLabel),
            ) {
                put("zoomed", true)
                if (name.isNotBlank()) put("name", name)
            },
            view = zoomedView,
        )
    }

    private data class LookOutcome(
        val answer: JsonObject,
        val view: CoreView?,
    )

    private fun unwrapWorkEnvelope(rawWork: JsonObject, fallbackTool: String): Pair<String, JsonObject> {
        val explicit = rawWork.stringField("kind") ?: rawWork.stringField("type")
        if (explicit != null) return explicit.lowercase() to rawWork
        if (rawWork.size == 1) {
            val (key, value) = rawWork.entries.first()
            val lower = key.lowercase()
            if (lower in KNOWN_WORK_KEYS) {
                return when (value) {
                    is JsonObject -> lower to value
                    is JsonPrimitive -> lower to buildJsonObject {
                        when (lower) {
                            "open_url" -> put("url", value)
                            "playback" -> put("action", value)
                            else -> put("value", value)
                        }
                    }
                    is JsonArray -> lower to buildJsonObject { put("calls", value) }
                }
            }
        }
        return fallbackTool.lowercase() to rawWork
    }

    private fun encodeReport(report: CoreReport): JsonElement =
        controlCoreJson.encodeToJsonElement(CoreReport.serializer(), report)

    private companion object {
        const val DEFAULT_PROGRAM_TIMEOUT_MS = 60_000L
        val VIEW_WORK_KINDS = setOf("steps", "act", "do_steps", "batch", "open_url")
        val KNOWN_WORK_KEYS = setOf(
            "steps", "batch", "look", "read", "playback", "program", "native", "open_url", "system",
        )
    }
}

internal fun parseRejectedTargets(element: JsonElement?): List<CoreRejectedTarget> {
    val array = element.jsonArrayOrNull() ?: return emptyList()
    return array.mapNotNull { item ->
        runCatching {
            controlCoreJson.decodeFromJsonElement(CoreRejectedTarget.serializer(), item)
        }.getOrNull()
    }
}
