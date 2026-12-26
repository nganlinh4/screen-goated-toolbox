package dev.screengoated.toolbox.mobile.phonecontrol.core

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidFileProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.ExactReplacement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.PhoneControlArtifactStore
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.AndroidChromeCdpProvider
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Connects [AndroidFileProvider] (atomic edits with `FileNamespaceNative`),
 * [PhoneControlArtifactStore], clipboard writes, and [AndroidChromeCdpProvider]
 * page/form/dialog helpers into [AndroidHandsPlatform] for Dual-Core execution.
 */
internal class AndroidHandsFileAndBrowserOps(
    private val appContext: Context,
    private val fileProvider: AndroidFileProvider,
    private val artifacts: PhoneControlArtifactStore,
    private val cdpProvider: AndroidChromeCdpProvider?,
) {
    fun listFiles(
        path: String,
        kind: String?,
        extensions: Set<String>,
        sortBy: String,
        descending: Boolean,
        limit: Int,
    ): AndroidProviderResult = fileProvider.list(path, kind, extensions, sortBy, descending, limit)

    suspend fun exactReplaceFile(
        path: String,
        expectedSha256: String,
        replacements: List<ExactReplacement>,
        owner: PhoneControlEffectOwner,
    ): AndroidProviderResult = fileProvider.withTarget(path) { target ->
        fileProvider.exactReplace(target, expectedSha256, replacements, owner)
    }

    fun saveArtifact(
        artifactId: String,
        path: String,
        overwrite: Boolean,
        owner: PhoneControlEffectOwner,
    ): AndroidProviderResult {
        val prepared = try {
            fileProvider.prepareArtifactSave(artifactId, path, overwrite)
        } catch (error: Throwable) {
            return fileProvider.preparationFailure(error)
        }
        return prepared.use { saved -> saved.commit(owner) }
    }

    fun readArtifact(artifactId: String): AndroidProviderResult {
        val artifact = artifacts.get(artifactId)
            ?: return AndroidProviderResult.Failure("artifact_not_found", "Unknown artifact ID.")
        return AndroidProviderResult.Success(
            buildJsonObject {
                put("id", artifact.id)
                put("mime_type", artifact.mimeType)
                put("sha256", artifact.sha256)
                put("byte_count", artifact.bytes.size)
                artifact.name?.let { put("source_name", it) }
                if (artifact.mimeType.startsWith("text/") || artifact.mimeType.contains("json")) {
                    put("text", artifact.bytes.toString(Charsets.UTF_8).take(MAX_ARTIFACT_TEXT_CHARS))
                }
            },
        )
    }

    fun writeClipboard(text: String, owner: PhoneControlEffectOwner? = null): AndroidProviderResult {
        val manager = appContext.getSystemService(ClipboardManager::class.java)
            ?: return AndroidProviderResult.Failure("capability_unavailable", "ClipboardManager unavailable.")
        return dispatchWithEffectOwner(
            owner = owner,
            cancelled = {
                AndroidProviderResult.Failure(
                    code = "operation_cancelled",
                    message = "The owned operation was cancelled before clipboard write.",
                    effect = dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty.PROVEN_NO_EFFECT,
                )
            },
        ) {
            runCatching {
                manager.setPrimaryClip(ClipData.newPlainText("SGT Phone Control", text))
                AndroidProviderResult.Success(buildJsonObject { put("chars", text.length) })
            }.getOrElse { error ->
                AndroidProviderResult.Failure("clipboard_write_failed", error.message ?: "Clipboard write failed.")
            }
        }
    }

    suspend fun cdpHistory(direction: String): AndroidProviderResult = withBoundCdp { cdp ->
        dispatchOwnedCdpMutation { cdp.history(direction).toProviderResult() }
    }

    suspend fun cdpEval(code: String): AndroidProviderResult = withBoundCdp { cdp ->
        dispatchOwnedCdpMutation { cdp.eval(code).toProviderResult() }
    }

    suspend fun cdpDialog(accept: Boolean, promptText: String?): AndroidProviderResult = withBoundCdp { cdp ->
        dispatchOwnedCdpMutation { cdp.dialog(accept, promptText).toProviderResult() }
    }

    suspend fun cdpUpload(selector: String, path: String): AndroidProviderResult = withBoundCdp { cdp ->
        dispatchOwnedCdpMutation { cdp.upload(selector, path).toProviderResult() }
    }

    suspend fun cdpWaitFor(selector: String, timeoutMs: Long): AndroidProviderResult = withBoundCdp { cdp ->
        val outcome = cdp.waitFor(selector, timeoutMs)
        outcome.toProviderResult()
    }

    private suspend fun dispatchOwnedCdpMutation(
        block: suspend () -> AndroidProviderResult,
    ): AndroidProviderResult = dispatchSuspendWithEffectOwner(
        owner = null,
        cancelled = {
            AndroidProviderResult.Failure(
                code = "operation_cancelled",
                message = "The owned operation was cancelled before browser dispatch.",
                effect = dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty.PROVEN_NO_EFFECT,
            )
        },
        block = block,
    )

    private suspend fun withBoundCdp(
        block: suspend (AndroidChromeCdpProvider) -> AndroidProviderResult,
    ): AndroidProviderResult {
        val cdp = cdpProvider?.takeIf(AndroidChromeCdpProvider::hasBoundTarget)
            ?: return AndroidProviderResult.Failure("capability_unavailable", "No attached CDP tab.")
        return block(cdp)
    }

    private fun dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.BrowserProviderOutcome.toProviderResult():
        AndroidProviderResult = if (code == "ok") {
        AndroidProviderResult.Success(data)
    } else {
        AndroidProviderResult.Failure(code, data["message"]?.toString() ?: code, data = data)
    }

    private companion object {
        const val MAX_ARTIFACT_TEXT_CHARS = 64_000
    }
}
