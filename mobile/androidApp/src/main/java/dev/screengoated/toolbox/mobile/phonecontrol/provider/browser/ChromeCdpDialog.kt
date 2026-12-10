package dev.screengoated.toolbox.mobile.phonecontrol.provider.browser

import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Answers the JavaScript dialog (alert, confirm, prompt, beforeunload) that
 * blocks the bound tab, as Windows `browser_dialog` does. A refusal before
 * dispatch is proven no effect; Chrome's rejection (no dialog showing) and a
 * session lost after dispatch keep the transport's effect certainty.
 */
internal suspend fun ChromeCdpController.dialog(
    accept: Boolean,
    promptText: String?,
): BrowserProviderOutcome = mutex.withLock {
    val current = bound ?: return@withLock noBoundTarget()
    val answered = current.session.send(
        JAVASCRIPT_DIALOG_METHOD,
        javascriptDialogParams(accept, promptText),
    )
    if (answered is CdpCommandResult.Failure) return@withLock answered.toOutcome()
    success(
        effect = EffectCertainty.MAY_HAVE_OCCURRED,
        snapshotInvalidated = true,
        data = buildJsonObject {
            javascriptDialogReceipt(accept, promptText).forEach { (key, value) -> put(key, value) }
            put("target", current.binding.toWireJson())
        },
    )
}

/** `promptText` is sent only when accepting. */
internal fun javascriptDialogParams(accept: Boolean, promptText: String?): JsonObject =
    buildJsonObject {
        put("accept", accept)
        if (accept && promptText != null) put("promptText", promptText)
    }

internal fun javascriptDialogReceipt(accept: Boolean, promptText: String?): JsonObject =
    buildJsonObject {
        put("dialog_action", if (accept) "accepted" else "dismissed")
        put("prompt_text_sent", accept && promptText != null)
    }

internal const val JAVASCRIPT_DIALOG_METHOD = "Page.handleJavaScriptDialog"
