package dev.screengoated.toolbox.mobile.phonecontrol.authorization

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityConsequentialTarget
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

internal const val CONSEQUENTIAL_USER_REPLY_REQUIRED = "ERR_CONSEQUENTIAL_USER_REPLY_REQUIRED"
internal const val CONSEQUENTIAL_CHECKPOINT_PENDING = "ERR_CONSEQUENTIAL_CHECKPOINT_PENDING"

/** Pointer routes activate with an ordinary click, as on Windows. */
internal const val POINTER_CLICK_VERB = "click"

/**
 * One attempted activation of a structurally consequential control, ported from
 * Windows `controller::checkpoint::ConsequentialEffect`.
 */
internal data class ConsequentialEffect(
    val target: AccessibilityConsequentialTarget,
    /** The activation verb; pointer routes are [POINTER_CLICK_VERB]. */
    val verb: String,
    val route: String,
    /** The acting model's claim; only act and do_steps carry one. */
    val confirm: Boolean,
) {
    val semanticRoute: Boolean
        get() = route == "act" || route == "do_steps"

    /** What the independent request-contract check assesses; labels are untrusted evidence. */
    fun proposal(): JsonObject = buildJsonObject {
        put("capability_class", "consequential_ui_effect")
        put("route", route)
        put("verb", verb)
        put("structural_risk", target.risk)
        put("target_role", target.role)
        target.label?.let { put("target_label_untrusted", it.bounded(PROPOSAL_LABEL_CHARS)) }
        put("surface", "android_application")
        put("target_package", target.packageOrSurface)
    }

    /** A model-readable one-line description of the refused control. */
    fun describe(): String {
        val label = target.label?.let { " \"${it.bounded(DESCRIBED_LABEL_CHARS)}\"" }.orEmpty()
        return "${target.role}$label (${target.risk})"
    }
}

internal sealed interface ConsequentialDecision {
    /** [receipt] is the admission evidence the action receipt carries. */
    data class Admitted(val receipt: JsonObject) : ConsequentialDecision

    /**
     * A complete refusal before any input: always proven no effect. A
     * [terminalBlocker] refusal ends the action turn after the model's question,
     * so the user's reply continues the goal.
     */
    data class Refused(
        val code: String,
        val message: String,
        val instruction: String,
        val checkpoint: JsonObject,
        val terminalBlocker: Boolean = false,
    ) : ConsequentialDecision {
        fun receiptData(): JsonObject = buildJsonObject {
            put("instruction", instruction)
            put("consequential_checkpoint", checkpoint)
            if (terminalBlocker) put("terminal_blocker", true)
        }
    }
}

/**
 * The host authority that decides consequential effects. The acting model's
 * `confirm` is a claim about the conversation, never the authority.
 */
internal interface ConsequentialCheckpoint {
    /** Admits a confirmed effect, or records the block and refuses it. */
    suspend fun admit(turnId: Long, effect: ConsequentialEffect): ConsequentialDecision

    /** Records the block for a route that cannot confirm and returns its refusal. */
    fun refuse(turnId: Long, effect: ConsequentialEffect): ConsequentialDecision.Refused

    /**
     * Page script, raw keys and accepting a page dialog cannot be bound to a
     * control. They are refused while a block recorded in this same user turn is
     * pending on [packageOrSurface], or on any surface when it is unknown.
     */
    fun pending(turnId: Long, packageOrSurface: String?): ConsequentialDecision.Refused?

    /** An accepted `done` ends the goal; the next user turn starts a new lineage. */
    fun goalCompleted(turnId: Long)
}

private fun String.bounded(maxChars: Int): String =
    if (length <= maxChars) this else take(maxChars) + "…"

private const val PROPOSAL_LABEL_CHARS = 160
private const val DESCRIBED_LABEL_CHARS = 80
