package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import java.util.Base64
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Executes `batch` work items (`rows` and `every` pass specs) matching
 * `native/control_core/src/jni_bridge/protocol.rs::serialize_batch` and the
 * shared batch semantics in `docs/COMPUTER_CONTROL_DEVELOPMENT.md`.
 */
internal class AndroidHostHandsBatch(
    private val eyes: AndroidHostEyes,
    private val platform: HandsPlatform,
    private val isCancelled: (PhoneControlEffectOwner) -> Boolean,
    private val onProgress: (String?) -> Unit,
    private val currentScreen: () -> CoreScreen,
    private val checkBatchPass: (ByteArray) -> BatchPassCheckOutcome = {
        BatchPassCheckOutcome.Unchecked("batch pass check bridge unavailable")
    },
    private val clockMs: () -> Long = System::currentTimeMillis,
    private val executeSteps: suspend (
        steps: JsonArray,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ) -> StepsBatchResult,
) {
    private data class BatchRunState(
        val goal: String,
        val afterEach: String,
        val startedMs: Long,
        val passResults: MutableList<JsonObject> = mutableListOf(),
        val doneFor: MutableList<String> = mutableListOf(),
        val notedValues: MutableList<String> = mutableListOf(),
        val reportNotes: MutableList<String> = mutableListOf(),
        var newTab: Boolean = false,
        var finished: Int = 0,
        var uncheckedPasses: Int = 0,
        var unchangedStreak: Int = 0,
        var firstProblem: String? = null,
        var problemCode: String? = null,
        var problemBecause: String? = null,
        var stoppedBecause: String? = null,
        var endedReason: String? = null,
    )

    suspend fun execute(
        batch: JsonObject,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ): StepsBatchResult {
        val effectiveApp = batch.stringField("app")?.trim()?.takeIf(String::isNotEmpty) ?: context.expectedApp
        val afterEach = batch.stringField("after_each").orEmpty().trim()
        val passContext = context.copy(expectedApp = effectiveApp)
        val passesObj = batch["passes"].jsonObjectOrNull() ?: return StepsBatchResult(
            coreAnswer(finishedSteps = 0, of = 0, problem = "Batch missing passes specification.") {
                put("code", "invalid_arguments")
            },
            newTab = false,
        )
        return when (val kind = passesObj.stringField("kind").orEmpty().lowercase()) {
            "rows" -> executeRows(passesObj, afterEach, owner, passContext, resolvedTargets)
            "every" -> executeEvery(passesObj, afterEach, owner, passContext, resolvedTargets)
            else -> StepsBatchResult(
                coreAnswer(
                    finishedSteps = 0,
                    of = 0,
                    problem = "Unsupported batch passes kind '$kind'.",
                ) {
                    put("code", "invalid_arguments")
                },
                newTab = false,
            )
        }
    }

    private suspend fun executeRows(
        passesObj: JsonObject,
        afterEach: String,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ): StepsBatchResult {
        val rows = passesObj["passes"].jsonArrayOrNull() ?: JsonArray(emptyList())
        val cappedRows = rows.take(MAX_BATCH_PASSES)
        if (cappedRows.isEmpty()) {
            return StepsBatchResult(
                coreAnswer(
                    finishedSteps = 0,
                    of = 0,
                    problem = "Batch has no passes to execute.",
                ) {
                    put("code", "invalid_arguments")
                    put("passes", JsonArray(emptyList()))
                },
                newTab = false,
            )
        }
        val state = BatchRunState(goal = context.goal, afterEach = afterEach, startedMs = clockMs())
        for ((rowIdx, rowEl) in cappedRows.withIndex()) {
            if (isCancelled(owner)) {
                state.stoppedBecause = "withdrawn"
                break
            }
            if (clockMs() - state.startedMs >= MAX_BATCH_DURATION_MS) {
                state.endedReason = TOOK_TOO_LONG
                break
            }
            val row = rowEl.jsonObjectOrNull() ?: continue
            val label = row.stringField("label")?.takeIf(String::isNotBlank) ?: "row ${rowIdx + 1}"
            val steps = row["steps"].jsonArrayOrNull() ?: JsonArray(emptyList())
            onProgress("${rowIdx + 1}/${cappedRows.size}")
            val shouldContinue = runAndVerifyPass(
                passNumber = rowIdx + 1,
                label = label,
                steps = steps,
                owner = owner,
                context = context,
                resolvedTargets = resolvedTargets,
                state = state,
            )
            if (!shouldContinue) break
        }
        if (state.endedReason == null && state.firstProblem == null && state.stoppedBecause == null) {
            state.endedReason = "every row had its pass"
        }
        onProgress(null)
        return buildBatchResult(state, planned = cappedRows.size)
    }

    private suspend fun executeEvery(
        passesObj: JsonObject,
        afterEach: String,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ): StepsBatchResult {
        val templateSteps = passesObj["steps"].jsonArrayOrNull() ?: JsonArray(emptyList())
        val wantName = passesObj.stringField("name")?.takeIf(String::isNotBlank)
        val wantKind = passesObj.stringField("control_kind")?.lowercase()?.takeIf(String::isNotBlank)
        val wantWithin = passesObj.stringField("within")?.lowercase()?.takeIf(String::isNotBlank)
        val maxPasses = (passesObj.intField("most") ?: DEFAULT_MAX_PASSES).coerceIn(1, MAX_BATCH_PASSES)
        val state = BatchRunState(goal = context.goal, afterEach = afterEach, startedMs = clockMs())
        val ledger = AndroidBatchLedger()
        var emptyScrolls = 0

        while (true) {
            if (isCancelled(owner)) {
                state.stoppedBecause = "withdrawn"
                break
            }
            if (state.finished >= maxPasses) {
                state.endedReason = "the most passes that were asked for are done; there may be more"
                break
            }
            if (clockMs() - state.startedMs >= MAX_BATCH_DURATION_MS) {
                state.endedReason = TOOK_TOO_LONG
                break
            }
            val passView = runCatching { eyes.look() }.getOrNull()
            val passRevision = eyes.lastVisualRevision()
            val obs = platform.observe()
            if (obs == null) {
                state.firstProblem = "Accessibility unavailable for batch iteration."
                state.problemCode = "capability_unavailable"
                break
            }
            val screen = passView?.screen ?: currentScreen()
            val front = obs.windows.firstOrNull { (it.active || it.focused) && !it.controllerOwned }
            val summaries = eyes.buildControlSummaries(obs, screen, front?.id?.toLong())
            val visible = findCandidates(summaries, wantName, wantKind, wantWithin, context)
            when (val turn = ledger.turn(visible)) {
                BatchLedgerTurn.Unclear -> {
                    state.firstProblem = "batch_identity_ambiguous"
                    state.problemCode = "batch_identity_ambiguous"
                    state.problemBecause = "Duplicate matching controls could not be told apart uniquely."
                    break
                }
                is BatchLedgerTurn.Next -> {
                    emptyScrolls = 0
                    val item = turn.remaining.first()
                    val passNumber = state.finished + 1
                    ledger.begin(item, visible)
                    onProgress("$passNumber")
                    val bound = bindItSteps(templateSteps, item)
                    val boundView = passView?.copy(
                        screen = screen,
                        frontId = front?.id?.toLong() ?: passView.frontId,
                        frontTitle = front?.title?.takeIf(String::isNotBlank)
                            ?: front?.packageName
                            ?: passView.frontTitle,
                        snapshot = passView.snapshot.copy(controls = summaries),
                    )
                    val itemContext = context.copy(
                        boundTargetSteps = bound.boundTargetSteps,
                        boundToSteps = bound.boundToSteps,
                        boundLastShown = boundView,
                        boundVisualRevision = passRevision,
                    )
                    val label = item.owner?.takeIf(String::isNotBlank)?.let { "${item.name} in $it" } ?: item.name
                    val shouldContinue = runAndVerifyPass(
                        passNumber = passNumber,
                        label = label,
                        steps = bound.steps,
                        owner = owner,
                        context = itemContext,
                        resolvedTargets = resolvedTargets,
                        state = state,
                        initialBeforeView = passView,
                    )
                    if (!shouldContinue) break
                }
                BatchLedgerTurn.NoneLeft -> {
                    if (emptyScrolls >= MAX_EMPTY_SCROLLS) {
                        state.firstProblem = "Batch stopped after $MAX_EMPTY_SCROLLS empty scrolls while the screen kept moving."
                        state.problemCode = "batch_scroll_limit"
                        state.problemBecause = "reached empty scroll limit before verifying end of list"
                        break
                    }
                    val beforeScroll = passView ?: runCatching { eyes.look() }.getOrNull()
                    val scrollStep = buildJsonArray {
                        add(buildJsonObject {
                            put("action", buildJsonObject {
                                put("kind", "scroll")
                                put("direction", "down")
                                put("notches", SCROLL_NOTCHES)
                            })
                            put("target", JsonObject(emptyMap()))
                            put("optional", false)
                        })
                    }
                    val scrollContext = context.copy(
                        expectedVisualRevision = passRevision ?: context.expectedVisualRevision,
                    )
                    val scrollRes = executeSteps(scrollStep, owner, scrollContext, resolvedTargets)
                    if (isCancelled(owner) || scrollRes.body.stringField("status") == "stopped") {
                        state.stoppedBecause = scrollRes.body.stringField("because") ?: "withdrawn"
                        break
                    }
                    ledger.scrolled()
                    if (!scrollRes.body.isCoreDone()) {
                        state.firstProblem = scrollRes.body.stringField("problem")
                            ?: "Could not scroll to check for more matching controls."
                        state.problemCode = scrollRes.body.stringField("code") ?: "scroll_failed"
                        state.problemBecause = scrollRes.body.stringField("because")
                            ?: "scroll failed before verifying end of list"
                        break
                    }
                    val afterScroll = runCatching { eyes.look() }.getOrNull()
                    val afterObs = platform.observe()
                    val beforeGlance = decodeGlance(beforeScroll)
                    val afterGlance = decodeGlance(afterScroll)
                    val visualMoved = if (beforeGlance != null && afterGlance != null &&
                        beforeGlance.isNotEmpty() && afterGlance.isNotEmpty()
                    ) {
                        glanceChanged(beforeGlance, afterGlance)
                    } else {
                        null
                    }
                    val elementsMoved = afterObs != null && elementSignature(obs) != elementSignature(afterObs)
                    val moved = visualMoved == true || elementsMoved || (visualMoved == null && afterObs == null)
                    if (!moved) {
                        val afterFront = afterObs?.windows?.firstOrNull { (it.active || it.focused) && !it.controllerOwned }
                        val afterVisible = afterObs?.let {
                            findCandidates(
                                eyes.buildControlSummaries(it, afterScroll?.screen ?: screen, afterFront?.id?.toLong()),
                                wantName,
                                wantKind,
                                wantWithin,
                                context,
                            )
                        }.orEmpty()
                        when (ledger.turn(afterVisible)) {
                            is BatchLedgerTurn.Next -> {
                                emptyScrolls = 0
                                continue
                            }
                            BatchLedgerTurn.Unclear -> {
                                state.firstProblem = "batch_identity_ambiguous"
                                state.problemCode = "batch_identity_ambiguous"
                                state.problemBecause = "Duplicate matching controls could not be told apart uniquely."
                                break
                            }
                            BatchLedgerTurn.NoneLeft -> {
                                finalizeEmptyEvery(state)
                                break
                            }
                        }
                    }
                    emptyScrolls += 1
                }
            }
        }
        onProgress(null)
        return buildBatchResult(state, planned = null)
    }

    private suspend fun runAndVerifyPass(
        passNumber: Int,
        label: String,
        steps: JsonArray,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
        state: BatchRunState,
        initialBeforeView: CoreView? = null,
    ): Boolean {
        val beforeView = initialBeforeView ?: runCatching { eyes.look() }.getOrNull()
        if (isCancelled(owner)) {
            state.stoppedBecause = "withdrawn"
            return false
        }
        val res = executeSteps(steps, owner, context, resolvedTargets)
        if (res.newTab) state.newTab = true
        if (isCancelled(owner)) {
            state.stoppedBecause = "withdrawn"
            return false
        }
        if (!res.body.isCoreDone()) {
            if (res.body.stringField("status") == "stopped") {
                state.stoppedBecause = res.body.stringField("because") ?: "withdrawn"
            } else {
                state.firstProblem = res.body.stringField("problem") ?: "Batch pass $passNumber failed."
                state.problemCode = res.body.stringField("code")
            }
            state.passResults.add(buildJsonObject {
                put("pass", passNumber)
                put("label", label)
                put("ok", false)
                put("result", res.body)
            })
            return false
        }

        val afterView = runCatching { eyes.look() }.getOrNull()
        if (isCancelled(owner)) {
            state.stoppedBecause = "withdrawn"
            return false
        }
        val beforeGlance = decodeGlance(beforeView)
        val afterGlance = decodeGlance(afterView)
        val changed = if (beforeGlance != null && afterGlance != null &&
            beforeGlance.isNotEmpty() && afterGlance.isNotEmpty()
        ) {
            glanceChanged(beforeGlance, afterGlance)
        } else {
            null
        }
        state.unchangedStreak = if (changed == false) state.unchangedStreak + 1 else 0
        collectReadNotes(label, res.body, state.notedValues)

        var unchecked = false
        if (state.unchangedStreak >= MAX_UNCHANGED_STREAK) {
            state.firstProblem = "no_visible_change"
            state.problemCode = "no_visible_change"
            state.problemBecause = "the last $MAX_UNCHANGED_STREAK passes changed nothing on the screen"
            state.passResults.add(buildJsonObject {
                put("pass", passNumber)
                put("label", label)
                put("ok", false)
                put("changed", false)
                put("result", res.body)
            })
            return false
        }

        if (state.afterEach.isNotBlank()) {
            val req = encodeBatchPassCheckRequest(
                goal = state.goal,
                afterEach = state.afterEach,
                passLabel = label,
                passIndex = passNumber,
                afterJpegB64 = afterView?.jpegB64.orEmpty(),
                afterNotes = afterView?.notes.orEmpty(),
                beforeNotes = beforeView?.notes.orEmpty(),
                changed = changed == true,
            )
            val verdict = try {
                checkBatchPass(req)
            } catch (error: Throwable) {
                BatchPassCheckOutcome.Unchecked(error.message ?: error.javaClass.simpleName)
            }
            if (isCancelled(owner)) {
                state.stoppedBecause = "withdrawn"
                return false
            }
            when (verdict) {
                BatchPassCheckOutcome.Ok -> Unit
                is BatchPassCheckOutcome.Unchecked -> {
                    unchecked = true
                    state.uncheckedPasses += 1
                    state.reportNotes.add("pass $passNumber ($label) unchecked: ${verdict.reason}")
                }
                is BatchPassCheckOutcome.Problem -> {
                    state.firstProblem = "batch_pass_failed"
                    state.problemCode = "batch_pass_failed"
                    state.problemBecause = verdict.reason
                    state.passResults.add(buildJsonObject {
                        put("pass", passNumber)
                        put("label", label)
                        put("ok", false)
                        put("because", verdict.reason)
                        put("result", res.body)
                    })
                    return false
                }
                is BatchPassCheckOutcome.Stopped -> {
                    state.stoppedBecause = verdict.reason
                    state.passResults.add(buildJsonObject {
                        put("pass", passNumber)
                        put("label", label)
                        put("ok", false)
                        put("because", verdict.reason)
                        put("result", res.body)
                    })
                    return false
                }
            }
        }

        state.finished += 1
        state.doneFor.add(label)
        state.passResults.add(buildJsonObject {
            put("pass", passNumber)
            put("label", label)
            put("ok", true)
            if (changed != null) put("changed", changed)
            if (unchecked) put("unchecked", true)
            put("result", res.body)
        })
        return true
    }

    private fun buildBatchResult(state: BatchRunState, planned: Int?): StepsBatchResult {
        val combinedNotes = buildList {
            addAll(state.notedValues)
            addAll(state.reportNotes)
        }
        val body = coreAnswer(
            finishedSteps = state.finished,
            of = planned ?: state.finished,
            notes = combinedNotes,
            problem = if (state.stoppedBecause == null) state.firstProblem else null,
            stoppedBecause = state.stoppedBecause,
        ) {
            put("finished_passes", state.finished)
            if (state.doneFor.isNotEmpty()) {
                put("done_for", buildJsonArray { state.doneFor.forEach { add(JsonPrimitive(it)) } })
            }
            if (state.notedValues.isNotEmpty()) {
                put("noted", buildJsonArray { state.notedValues.forEach { add(JsonPrimitive(it)) } })
            }
            if (state.uncheckedPasses > 0) {
                put("unchecked_passes", state.uncheckedPasses)
            }
            if (state.stoppedBecause == null && state.firstProblem == null && state.endedReason != null) {
                put("ended", state.endedReason)
            }
            if (state.stoppedBecause == null && state.firstProblem != null) {
                state.problemCode?.let { put("code", it) }
                state.problemBecause?.let { put("because", it) }
            }
            put("passes", JsonArray(state.passResults))
        }
        return StepsBatchResult(body, newTab = state.newTab)
    }

    private fun finalizeEmptyEvery(state: BatchRunState) {
        if (state.finished == 0) {
            state.firstProblem = "No matching controls found."
            state.problemCode = "no_matching_controls"
        } else {
            state.endedReason = "none is left from the place it began down to the end"
        }
    }

    private fun findCandidates(
        controls: List<CoreControlSummary>,
        wantName: String?,
        wantKind: String?,
        wantWithin: String?,
        context: ActionExecutionContext,
    ): List<CoreControlSummary> {
        val base = controls.filter { c ->
            val kindOk = wantKind == null || c.kind.lowercase() == wantKind
            val withinOk = wantWithin == null || c.owner.orEmpty().lowercase().contains(wantWithin)
            kindOk && withinOk && !isSummaryRejected(context.fromUrl, c, context.rejected)
        }
        if (wantName == null) return base
        val plainWanted = plainControlName(wantName)
        val exact = base.filter { plainWanted.isNotEmpty() && plainControlName(it.name) == plainWanted }
        return if (exact.isNotEmpty()) {
            exact
        } else {
            val lowerWanted = wantName.lowercase()
            base.filter { it.name.lowercase().contains(lowerWanted) }
        }
    }

    private fun collectReadNotes(label: String, body: JsonObject, target: MutableList<String>) {
        body["steps"].jsonArrayOrNull().orEmpty().forEach { stepEl ->
            val stepObj = stepEl.jsonObjectOrNull() ?: return@forEach
            val action = stepObj.stringField("action")
            val note = stepObj.stringField("note")?.takeIf(String::isNotBlank) ?: return@forEach
            if (action == "read_text" && stepObj.booleanField("ok") == true) {
                target.add("$label: $note")
            }
        }
    }

    private fun decodeGlance(view: CoreView?): ByteArray? {
        val b64 = view?.glanceB64?.takeIf(String::isNotEmpty) ?: return null
        return runCatching { Base64.getDecoder().decode(b64) }.getOrNull()
    }

    private data class BoundSteps(
        val steps: JsonArray,
        val boundTargetSteps: Set<Int>,
        val boundToSteps: Set<Int>,
    )

    private fun elementSignature(obs: AccessibilityObservation): List<List<String>> =
        obs.elements
            .filter { it.visible && !it.controllerOwned }
            .map { el ->
                listOf(
                    el.viewId.orEmpty(),
                    el.role,
                    el.label.orEmpty(),
                    el.value.orEmpty(),
                    "${el.bounds.left},${el.bounds.top},${el.bounds.right},${el.bounds.bottom}",
                )
            }

    private fun bindItSteps(templateSteps: JsonArray, item: CoreControlSummary): BoundSteps {
        val boundTargetSteps = mutableSetOf<Int>()
        val boundToSteps = mutableSetOf<Int>()
        val expanded = buildJsonArray {
            templateSteps.forEachIndexed { index, element ->
                val step = element.jsonObjectOrNull()
                if (step == null) {
                    add(element)
                } else {
                    if (step["target"].isItPlaceholder()) boundTargetSteps += index
                    if (step["action"].jsonObjectOrNull()?.get("to").isItPlaceholder()) boundToSteps += index
                    add(bindItTarget(step, item))
                }
            }
        }
        return BoundSteps(expanded, boundTargetSteps, boundToSteps)
    }

    private fun JsonElement?.isItPlaceholder(): Boolean =
        this is JsonObject && stringField("name") == "{it}"

    private fun bindItTarget(value: JsonElement, item: CoreControlSummary): JsonElement = when (value) {
        is JsonObject -> buildJsonObject {
            value.forEach { (k, v) ->
                if ((k == "target" || k == "to") && v.isItPlaceholder()) {
                    put(k, buildJsonObject {
                        put("id", item.id)
                        put("name", item.name)
                        put("point", buildJsonArray { add(JsonPrimitive(item.x)); add(JsonPrimitive(item.y)) })
                    })
                } else {
                    put(k, bindItTarget(v, item))
                }
            }
        }
        is JsonArray -> buildJsonArray { value.forEach { add(bindItTarget(it, item)) } }
        else -> value
    }

    private companion object {
        const val DEFAULT_MAX_PASSES = 100
        const val MAX_BATCH_PASSES = 200
        const val MAX_BATCH_DURATION_MS = 15L * 60L * 1_000L
        const val MAX_UNCHANGED_STREAK = 2
        const val MAX_EMPTY_SCROLLS = 8
        const val SCROLL_NOTCHES = 5
        const val TOOK_TOO_LONG = "it took too long; there may be more"
    }
}
