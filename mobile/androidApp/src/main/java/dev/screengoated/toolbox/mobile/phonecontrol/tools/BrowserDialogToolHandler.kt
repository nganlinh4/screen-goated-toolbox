package dev.screengoated.toolbox.mobile.phonecontrol.tools

import dev.screengoated.toolbox.mobile.phonecontrol.authorization.ConsequentialCheckpoint
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.BrowserProviderOutcome
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

/**
 * `browser_dialog {accept, prompt_text?}` on the bound CDP tab. Accepting is
 * held like page script while a same-turn consequential block is pending;
 * dismissing never is. `prompt_text` is validated and sent only when accepting.
 */
internal suspend fun handleBrowserDialog(
    job: PhoneControlToolJobContext,
    args: JsonObject,
    checkpoint: ConsequentialCheckpoint,
    answer: suspend (accept: Boolean, promptText: String?) -> BrowserProviderOutcome,
): PhoneControlToolExecution {
    val accept = (args["accept"] as? JsonPrimitive)?.takeUnless { it.isString }?.booleanOrNull
        ?: return dialogArgument(job, "accept must be a boolean", "accept")
    val promptText = if (accept) {
        when (val value = args["prompt_text"]) {
            null -> null
            else -> (value as? JsonPrimitive)?.takeIf { it.isString }?.content
                ?.takeIf { it.length <= MAX_DIALOG_PROMPT_CHARS }
                ?: return dialogArgument(
                    job,
                    "prompt_text must be a string of at most $MAX_DIALOG_PROMPT_CHARS characters",
                    "prompt_text",
                )
        }
    } else {
        null
    }
    if (accept) {
        checkpoint.pending(job.turnId, packageOrSurface = null)?.let { refusal ->
            return consequentialPendingExecution(
                job,
                BROWSER_DIALOG_TOOL,
                BROWSER_DEVTOOLS_CAPABILITY,
                BROWSER_CDP_PROVIDER,
                observationGeneration = 0,
                refusal,
            )
        }
    }
    return browserProviderExecution(
        job,
        BROWSER_DIALOG_TOOL,
        BROWSER_DEVTOOLS_CAPABILITY,
        answer(accept, promptText),
    )
}

private fun dialogArgument(
    job: PhoneControlToolJobContext,
    message: String,
    field: String,
): PhoneControlToolExecution = invalidArgs(
    job,
    BROWSER_DIALOG_TOOL,
    message,
    argumentField = field,
    contractReason = "missing_or_invalid",
    code = "ERR_BROWSER_DIALOG_ARGUMENT",
)

private const val BROWSER_DIALOG_TOOL = "browser_dialog"
private const val BROWSER_DEVTOOLS_CAPABILITY = "browser_devtools"
private const val BROWSER_CDP_PROVIDER = "browser_cdp"
private const val MAX_DIALOG_PROMPT_CHARS = 4_096
