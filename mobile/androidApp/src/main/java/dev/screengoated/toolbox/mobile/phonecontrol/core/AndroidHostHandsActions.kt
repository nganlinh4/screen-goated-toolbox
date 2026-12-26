package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

internal data class StepsBatchResult(
    val body: JsonObject,
    val newTab: Boolean,
)

/**
 * Executes step plans and repeated batches formatted by
 * `native/control_core/src/jni_bridge/protocol.rs::serialize_step` / `serialize_batch`.
 *
 * Enforces state-checked toggles (`turn_on`/`turn_off`), `by_id_agrees`,
 * `is_stale_against`, name+point proximity scoring, post-resolution vetting via
 * the shared Rust core, picture-revision coordinate checks, `inputHeld` pauses,
 * and cancellable waits.
 */
internal class AndroidHostHandsActions(
    private val eyes: AndroidHostEyes,
    private val platform: HandsPlatform,
    private val isCancelled: (PhoneControlEffectOwner) -> Boolean,
    private val isInputHeld: () -> Boolean = { false },
    private val currentScreenProvider: () -> CoreScreen = { eyes.lastScreen() ?: eyes.activeScreen() },
    private val vetResolvedTarget: (ByteArray) -> ResolvedTargetVetOutcome = {
        ResolvedTargetVetOutcome.Unavailable("target vetting bridge unavailable")
    },
    private val checkBatchPass: (ByteArray) -> BatchPassCheckOutcome = {
        BatchPassCheckOutcome.Unchecked("batch pass check bridge unavailable")
    },
    waitPollIntervalMs: Long = 120L,
    toggleSettleMs: Long = AndroidHostHandsToggle.DEFAULT_TOGGLE_SETTLE_MS,
    clockMs: () -> Long = System::currentTimeMillis,
    private val onProgress: (String?) -> Unit = {},
) {
    private val pipeline = AndroidHostHandsTargetPipeline(
        eyes = eyes,
        platform = platform,
        vetResolvedTarget = vetResolvedTarget,
        currentScreenProvider = currentScreenProvider,
    )
    private val gestures = AndroidHostHandsGestures(
        platform = platform,
        pipeline = pipeline,
        eyes = eyes,
        isCancelled = isCancelled,
        isInputHeld = isInputHeld,
        currentScreenProvider = currentScreenProvider,
    )
    private val toggles = AndroidHostHandsToggle(
        platform = platform,
        gestures = gestures,
        isCancelled = isCancelled,
        settleMs = toggleSettleMs,
    )
    private val waits = AndroidHostHandsWait(
        eyes = eyes,
        platform = platform,
        gestures = gestures,
        isCancelled = isCancelled,
        currentScreenProvider = currentScreenProvider,
        pollIntervalMs = waitPollIntervalMs,
        clockMs = clockMs,
    )
    private val input = AndroidHostHandsInput(
        platform = platform,
        gestures = gestures,
        isCancelled = isCancelled,
        focusTarget = { target, owner, context, resolvedTargets ->
            runPointerStepWithElement("click", target, owner, context, resolvedTargets)
        },
    )

    suspend fun executeSteps(
        steps: JsonArray,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ): StepsBatchResult {
        val results = mutableListOf<JsonObject>()
        val notes = mutableListOf<String>()
        var finished = 0
        var firstProblem: String? = null
        var problemCode: String? = null
        var newTab = false
        for ((index, element) in steps.withIndex()) {
            if (isCancelled(owner)) {
                return StepsBatchResult(
                    coreAnswer(
                        finishedSteps = finished,
                        of = steps.size,
                        notes = notes,
                        stoppedBecause = "withdrawn",
                    ) {
                        put("steps", JsonArray(results))
                    },
                    newTab = newTab,
                )
            }
            val step = element.jsonObjectOrNull() ?: continue
            val actionObj = step["action"].jsonObjectOrNull() ?: continue
            val kind = actionObj.stringField("kind").orEmpty().lowercase()
            val optional = step.booleanField("optional") == true
            val targetObj = step["target"].jsonObjectOrNull()
            if (stepUsesInputOrMutation(kind) && !gestures.awaitInputReady(owner)) {
                return StepsBatchResult(
                    coreAnswer(
                        finishedSteps = finished,
                        of = steps.size,
                        notes = notes,
                        stoppedBecause = "withdrawn",
                    ) {
                        put("steps", JsonArray(results))
                    },
                    newTab = newTab,
                )
            }
            val stepContext = context.forStep(index)
            val dragToContext = context.forStep(index, bound = index in context.boundToSteps)
            val stepResult = runSingleStep(kind, actionObj, targetObj, owner, stepContext, resolvedTargets, dragToContext)
            if (stepResult.newTab) newTab = true
            if (stepResult.ok) finished += 1
            stepResult.note?.takeIf(String::isNotBlank)?.let(notes::add)
            results.add(
                buildJsonObject {
                    put("index", index)
                    put("action", kind)
                    put("ok", stepResult.ok)
                    put("code", stepResult.code)
                    stepResult.note?.let { put("note", it) }
                    stepResult.resolved?.let { info ->
                        put("resolved", controlCoreJson.encodeToJsonElement(CoreResolvedTargetInfo.serializer(), info))
                    }
                },
            )
            if (!stepResult.ok && stepResult.code == "stopped") {
                return StepsBatchResult(
                    coreAnswer(
                        finishedSteps = finished,
                        of = steps.size,
                        notes = notes,
                        stoppedBecause = stepResult.note ?: "withdrawn",
                    ) {
                        put("steps", JsonArray(results))
                    },
                    newTab = newTab,
                )
            }
            if (!stepResult.ok && !(optional && isOptionalSkippableAbsence(stepResult.code))) {
                firstProblem = stepResult.note ?: "Step ${index + 1} ($kind) failed (${stepResult.code})."
                problemCode = stepResult.code
                break
            }
        }
        return StepsBatchResult(
            body = coreAnswer(
                finishedSteps = finished,
                of = steps.size,
                notes = notes,
                problem = firstProblem,
            ) {
                if (firstProblem != null && problemCode != null) put("code", problemCode)
                put("steps", JsonArray(results))
            },
            newTab = newTab,
        )
    }

    private val batchRunner = AndroidHostHandsBatch(
        eyes = eyes,
        platform = platform,
        isCancelled = isCancelled,
        onProgress = onProgress,
        currentScreen = currentScreenProvider,
        checkBatchPass = checkBatchPass,
        executeSteps = ::executeSteps,
    )

    suspend fun executeBatch(
        batch: JsonObject,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ): StepsBatchResult = batchRunner.execute(batch, owner, context, resolvedTargets)

    private suspend fun runSingleStep(
        kind: String,
        action: JsonObject,
        target: JsonObject?,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
        dragToContext: ActionExecutionContext = context,
    ): SingleStepOutcome {
        val parsedTarget = parseWireTarget(target)
        return when (kind) {
            "click" -> {
                val button = action.stringField("button").orEmpty().lowercase()
                val times = action.intField("times") ?: 1
                val pointerKind = when {
                    button == "right" -> "right_click"
                    times >= 2 -> "double_click"
                    else -> "click"
                }
                runPointerStep(pointerKind, parsedTarget, owner, context, resolvedTargets)
            }
            "switch" -> {
                val on = action.booleanField("on") ?: true
                runPointerStep(if (on) "turn_on" else "turn_off", parsedTarget, owner, context, resolvedTargets)
            }
            "hover" -> SingleStepOutcome(
                false,
                "unsupported_action",
                "Android has no hover pointer.",
            )
            "point_at" -> SingleStepOutcome(
                false,
                "unsupported_action",
                "Android has no stage pointer.",
            )
            "type" -> input.runTypeStep(action, parsedTarget, owner, context, resolvedTargets)
            "press", "hold_key" -> input.runKeyStep(kind, action, owner, context)
            "scroll" -> {
                val dir = action.stringField("direction") ?: "down"
                val notches = (action.intField("notches") ?: 3).coerceIn(1, 10)
                gestures.performScrollOutcome(dir, notches, owner, context.expectedVisualRevision)
            }
            "keep_scrolling" -> {
                val dir = action.stringField("direction") ?: "down"
                val speed = (action.intField("speed") ?: 3).coerceIn(1, 10)
                gestures.keepScrolling(dir, speed, owner, context.expectedVisualRevision)
            }
            "scroll_to" -> gestures.scrollTo(action.stringField("words").orEmpty(), owner, context.expectedVisualRevision)
            "drag" -> gestures.drag(
                parsedTarget,
                parseWireTarget(action["to"].jsonObjectOrNull()),
                owner,
                context,
                resolvedTargets,
                dragToContext,
            )
            "move_path" -> gestures.movePath(action, owner, context.expectedVisualRevision)
            "move_relative", "mouse_down", "mouse_up" ->
                SingleStepOutcome(false, "unsupported_action", "Action '$kind' is not supported via Android Accessibility gestures.")
            "switch_to" -> {
                if (!gestures.awaitInputReady(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
                toStepOutcome(platform.launchApp(action.stringField("window").orEmpty(), owner), owner)
            }
            "open" -> {
                val what = action.stringField("what").orEmpty()
                if (!gestures.awaitInputReady(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
                if (what.startsWith("http://") || what.startsWith("https://")) {
                    val res = platform.openUrl(what, owner)
                    toStepOutcome(res, owner, newTab = res is AndroidProviderResult.Success)
                } else {
                    toStepOutcome(platform.launchApp(what, owner), owner)
                }
            }
            "select_tab" -> {
                if (!gestures.awaitInputReady(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
                val res = platform.cdpSelectTab(action.stringField("tab").orEmpty())
                if (res.code == "operation_cancelled" || isCancelled(owner)) SingleStepOutcome(false, "stopped", "withdrawn")
                else SingleStepOutcome(res.ok, res.code, res.message)
            }
            "close_tab" -> {
                if (!gestures.awaitInputReady(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
                val res = platform.cdpCloseTab(action.stringField("tab"))
                if (res.code == "operation_cancelled" || isCancelled(owner)) SingleStepOutcome(false, "stopped", "withdrawn")
                else SingleStepOutcome(res.ok, res.code, res.message)
            }
            "wait_for" -> waits.runWaitFor(action, parsedTarget, owner, context)
            "read_text" -> {
                val words = action.stringField("words")
                val page = eyes.pageText()
                val snippet = if (!words.isNullOrBlank()) {
                    page.full.lines().filter { it.contains(words, ignoreCase = true) }.joinToString("\n")
                } else {
                    page.visible.ifEmpty { page.full }
                }
                if (snippet.isBlank()) {
                    val code = if (!words.isNullOrBlank()) "words_not_found" else "empty_text"
                    val msg = if (!words.isNullOrBlank()) {
                        "No text matching '$words' was found."
                    } else {
                        "No readable text was found on the screen."
                    }
                    SingleStepOutcome(false, code, msg)
                } else {
                    SingleStepOutcome(true, "ok", snippet.take(MAX_READ_NOTE_CHARS))
                }
            }
            else -> SingleStepOutcome(false, "unsupported_action", "Unsupported step action '$kind'.")
        }
    }

    private suspend fun runPointerStep(
        action: String,
        target: WireTarget,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ): SingleStepOutcome = runPointerStepWithElement(action, target, owner, context, resolvedTargets).outcome

    private suspend fun runPointerStepWithElement(
        action: String,
        target: WireTarget,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ): PointerStepResult {
        var bundle = when (
            val resolved = pipeline.resolveAndVet(
                target = target,
                context = context,
                resolvedTargets = resolvedTargets,
            )
        ) {
            is PointerResolveOutcome.Ready -> resolved.bundle
            is PointerResolveOutcome.Failed -> return PointerStepResult(resolved.outcome)
        }
        fun wrap(outcome: SingleStepOutcome) = PointerStepResult(
            outcome = outcome,
            expectedEditor = bundle.expectedEditor,
            preClickFocusedEditors = bundle.preClickFocusedEditors,
            tappedPixelPoint = bundle.hit.pixelPoint,
            originalPackageName = bundle.front?.packageName,
            originalWindowId = bundle.front?.id?.toLong(),
            originalDisplayId = bundle.front?.displayId,
        )
        if (action == "turn_on" || action == "turn_off") {
            val desiredOn = action == "turn_on"
            return wrap(
                toggles.runCheckedToggle(
                    bundle.hit.nodeId,
                    desiredOn,
                    bundle.obs,
                    bundle.lease,
                    bundle.hit,
                    owner,
                    context.expectedVisualRevision,
                ),
            )
        }
        while (true) {
            when (gestures.awaitInputReadyStatus(owner)) {
                InputReadiness.CANCELLED -> return wrap(SingleStepOutcome(false, "stopped", "withdrawn", bundle.hit.info))
                InputReadiness.READY -> break
                InputReadiness.RESUMED_AFTER_HOLD -> when (
                    val reval = pipeline.revalidateAfterHold(bundle, target, context)
                ) {
                    is PointerResolveOutcome.Ready -> bundle = reval.bundle
                    is PointerResolveOutcome.Failed -> return wrap(reval.outcome)
                }
            }
        }
        if (isCancelled(owner)) {
            return wrap(SingleStepOutcome(false, "stopped", "withdrawn", bundle.hit.info))
        }
        val nodeId = bundle.hit.nodeId
        if (nodeId != null && action == "click") {
            val nodeOutcome = platform.actNode(nodeId, AccessibilityActionVerb.CLICK, null)
            if (nodeOutcome.code == "operation_cancelled" || isCancelled(owner)) {
                return wrap(SingleStepOutcome(false, "stopped", "withdrawn", bundle.hit.info))
            }
            if (nodeOutcome.ok) return wrap(SingleStepOutcome(true, "ok", nodeOutcome.message, bundle.hit.info))
            if (nodeOutcome.certainty != HandsEffectCertainty.PROVEN_NO_EFFECT) {
                val code = if (nodeOutcome.certainty == HandsEffectCertainty.UNCERTAIN) {
                    nodeOutcome.code.takeIf { it.isNotBlank() && it != "ok" } ?: "uncertain_effect"
                } else {
                    nodeOutcome.code
                }
                return wrap(SingleStepOutcome(false, code, nodeOutcome.message, bundle.hit.info))
            }
            while (true) {
                when (gestures.awaitInputReadyStatus(owner)) {
                    InputReadiness.CANCELLED -> return wrap(SingleStepOutcome(false, "stopped", "withdrawn", bundle.hit.info))
                    InputReadiness.READY -> break
                    InputReadiness.RESUMED_AFTER_HOLD -> when (
                        val reval = pipeline.revalidateAfterHold(bundle, target, context)
                    ) {
                        is PointerResolveOutcome.Ready -> bundle = reval.bundle
                        is PointerResolveOutcome.Failed -> return wrap(reval.outcome)
                    }
                }
            }
        }
        if (isCancelled(owner)) {
            return wrap(SingleStepOutcome(false, "stopped", "withdrawn", bundle.hit.info))
        }
        val surfaceLease = bundle.lease ?: return wrap(
            SingleStepOutcome(false, "surface_unavailable", "No foreground surface lease is available for gesture input.", bundle.hit.info),
        )
        val (px, py) = bundle.hit.pixelPoint
        if (action == "double_click") {
            val dbl = platform.doubleTapPoint(
                surfaceLease, px.toFloat(), py.toFloat(), DOUBLE_CLICK_GAP_MS, owner,
                expectedVisualRevision = context.expectedVisualRevision,
            )
            return wrap(
                if (dbl.code == "operation_cancelled" || isCancelled(owner)) SingleStepOutcome(false, "stopped", "withdrawn", bundle.hit.info)
                else SingleStepOutcome(dbl.ok, dbl.code, dbl.message, bundle.hit.info),
            )
        }
        val holdMs = if (action == "right_click") LONG_PRESS_MS else null
        val first = platform.tapPoint(
            surfaceLease, px.toFloat(), py.toFloat(), holdMs, owner,
            expectedVisualRevision = context.expectedVisualRevision,
        )
        return wrap(
            if (first.code == "operation_cancelled" || isCancelled(owner)) SingleStepOutcome(false, "stopped", "withdrawn", bundle.hit.info)
            else SingleStepOutcome(first.ok, first.code, first.message, bundle.hit.info),
        )
    }

    private fun stepUsesInputOrMutation(kind: String): Boolean = kind != "read_text" && kind != "wait_for"

    private fun toStepOutcome(
        res: AndroidProviderResult,
        owner: PhoneControlEffectOwner,
        newTab: Boolean = false,
    ): SingleStepOutcome = when (res) {
        is AndroidProviderResult.Success -> SingleStepOutcome(true, "ok", null, newTab = newTab)
        is AndroidProviderResult.Failure ->
            if (res.code == "operation_cancelled" || isCancelled(owner)) SingleStepOutcome(false, "stopped", "withdrawn")
            else SingleStepOutcome(false, res.code, res.message)
    }

    private companion object {
        const val LONG_PRESS_MS = 650L
        const val DOUBLE_CLICK_GAP_MS = 80L
        const val MAX_READ_NOTE_CHARS = 4_000
    }
}
