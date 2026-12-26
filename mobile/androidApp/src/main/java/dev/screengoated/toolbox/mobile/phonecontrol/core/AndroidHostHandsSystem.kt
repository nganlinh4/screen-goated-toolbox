package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.ExactReplacement
import java.net.URI
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Handles non-step [Work] variants on Android: `program`, `open_url`, `read`,
 * `system`, `playback`, and `native`.
 *
 * Returns honest typed capability errors whenever an operation requires a
 * desktop-only surface or an elevated Android authority that is not ready.
 */
internal class AndroidHostHandsSystem(
    private val eyes: AndroidHostEyes,
    private val platform: HandsPlatform,
    playbackVerifyTimeoutMs: Long = 500L,
    playbackVerifyPollMs: Long = 50L,
    clockMs: () -> Long = System::currentTimeMillis,
    private val isInputHeld: () -> Boolean = { false },
) {
    private val playback = AndroidHostHandsPlayback(
        platform = platform,
        verifyTimeoutMs = playbackVerifyTimeoutMs,
        verifyPollMs = playbackVerifyPollMs,
        clockMs = clockMs,
        isInputHeld = isInputHeld,
    )
    suspend fun executeProgram(
        source: String,
        timeoutMs: Long,
        owner: PhoneControlEffectOwner,
        guardCheck: () -> Boolean = { true },
    ): JsonObject {
        if (source.isBlank()) {
            return problem("invalid_arguments", "Program source must not be empty.")
        }
        if (!awaitReady(guardCheck)) return stopped()
        val status = platform.runShell(source, timeoutMs, owner)
        return if (status.ok) {
            coreAnswer(finishedSteps = 1, of = 1) {
                put("stdout", status.stdout)
                put("stderr", status.stderr)
                status.exitCode?.let { put("exit_code", it) }
                status.providerId?.let { put("provider", it) }
            }
        } else {
            coreAnswer(finishedSteps = 0, of = 1, problem = status.message) {
                put("code", status.code)
                if (status.stdout.isNotEmpty()) put("stdout", status.stdout)
                if (status.stderr.isNotEmpty()) put("stderr", status.stderr)
                status.exitCode?.let { put("exit_code", it) }
                status.providerId?.let { put("provider", it) }
            }
        }
    }

    suspend fun executeOpenUrl(
        rawUrl: String,
        guardCheck: () -> Boolean = { true },
        owner: PhoneControlEffectOwner? = null,
    ): JsonObject {
        val trimmed = rawUrl.trim()
        val parsed = runCatching { URI(trimmed) }.getOrNull()
        val scheme = parsed?.scheme?.lowercase()
        if (parsed == null || scheme !in setOf("http", "https") || parsed.host.isNullOrBlank()) {
            return problem(
                "unsupported_url_scheme",
                "Only absolute http and https URLs are permitted.",
            )
        }
        if (!awaitReady(guardCheck)) return stopped()
        val cdpNav = platform.cdpNavigate(trimmed)
        if (cdpNav.code == "operation_cancelled" || !guardCheck()) return stopped()
        if (cdpNav.ok) {
            return coreAnswer(finishedSteps = 1, of = 1) {
                put("opened_url", trimmed)
                put("provider", "browser_cdp")
            }
        }
        if (!awaitReady(guardCheck)) return stopped()
        return fromProviderResult(platform.openUrl(trimmed, owner), guardCheck)
    }

    suspend fun executeRead(
        query: String?,
        from: Int,
        path: String?,
        guardCheck: () -> Boolean = { true },
    ): JsonObject {
        if (!guardCheck()) return stopped()
        if (!path.isNullOrBlank()) {
            return when (val file = platform.readFileText(path, DEFAULT_MAX_FILE_CHARS)) {
                is AndroidProviderResult.Success -> coreAnswer(finishedSteps = 1, of = 1) {
                    file.data.forEach { (k, v) -> put(k, v) }
                }
                is AndroidProviderResult.Failure -> problem(file.code, file.message)
            }
        }
        val request = buildJsonObject {
            if (!query.isNullOrBlank()) put("query", query)
            put("from", from.coerceAtLeast(0))
        }
        val pageJson = eyes.handleCall("eyes.read_page", request)
        return coreAnswer(finishedSteps = 1, of = 1) {
            put("page_text", pageJson)
        }
    }

    suspend fun executeSystem(
        action: String,
        args: JsonObject,
        owner: PhoneControlEffectOwner,
        guardCheck: () -> Boolean = { true },
    ): JsonObject {
        return when (action.lowercase()) {
            "capabilities" -> guarded(guardCheck) { fromProviderResult(platform.systemQuery("capabilities", "list")) }
            "storage" -> guarded(guardCheck) { fromProviderResult(platform.systemQuery("storage", "volumes")) }
            "audio" -> guarded(guardCheck) { fromProviderResult(platform.systemQuery("audio", "active_sessions")) }
            "process", "processes" -> guarded(guardCheck) { fromProviderResult(platform.systemQuery("process", "list_basic")) }
            "clipboard" -> guarded(guardCheck) { fromProviderResult(platform.systemQuery("clipboard", "text")) }
            "clipboard_set" -> {
                val text = args.stringField("text")
                    ?: return problem("invalid_arguments", "clipboard_set requires string field 'text'.")
                guardedMutation(guardCheck) { fromProviderResult(platform.writeClipboard(text, owner), guardCheck) }
            }
            "list_files" -> {
                val path = args.stringField("path")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "list_files requires non-empty string field 'path'.")
                val rawExtensions = args["extensions"]
                val extensions = if (rawExtensions == null || rawExtensions.nonNullOrNull() == null) {
                    emptySet()
                } else {
                    val arr = rawExtensions.jsonArrayOrNull()
                        ?: return problem("invalid_arguments", "list_files 'extensions' must be an array of strings.")
                    if (arr.any { it !is JsonPrimitive || !it.isString }) {
                        return problem("invalid_arguments", "list_files 'extensions' entries must be strings.")
                    }
                    arr.map { (it as JsonPrimitive).content }.toSet()
                }
                val limit = if (args["limit"].nonNullOrNull() != null) {
                    args.strictIntField("limit")?.takeIf { it >= 1 }
                        ?: return problem("invalid_arguments", "list_files 'limit' must be a positive integer.")
                } else {
                    100
                }
                val descending = if (args["descending"].nonNullOrNull() != null) {
                    args.strictBooleanField("descending")
                        ?: return problem("invalid_arguments", "list_files 'descending' must be a boolean.")
                } else {
                    true
                }
                guarded(guardCheck) {
                    fromProviderResult(
                        platform.listFiles(
                            path = path,
                            kind = args.stringField("kind"),
                            extensions = extensions,
                            sortBy = args.stringField("sort_by") ?: "modified",
                            descending = descending,
                            limit = limit.coerceIn(1, 2_000),
                        ),
                    )
                }
            }
            "exact_edit" -> {
                val path = args.stringField("path")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "exact_edit requires non-empty string field 'path'.")
                val expectedSha256 = args.stringField("expected_sha256")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "exact_edit requires non-empty string field 'expected_sha256'.")
                val rawReplacements = args["replacements"].jsonArrayOrNull()
                    ?.takeIf { it.isNotEmpty() }
                    ?: return problem("invalid_arguments", "exact_edit requires non-empty array field 'replacements'.")
                val replacements = ArrayList<ExactReplacement>(rawReplacements.size)
                for (el in rawReplacements) {
                    val obj = el.jsonObjectOrNull()
                        ?: return problem("invalid_arguments", "exact_edit replacement entry must be an object.")
                    val oldText = obj.stringField("old_text")?.takeIf(String::isNotEmpty)
                        ?: return problem("invalid_arguments", "exact_edit replacement requires non-empty string 'old_text'.")
                    val newText = obj.stringField("new_text")
                        ?: return problem("invalid_arguments", "exact_edit replacement requires string 'new_text'.")
                    val expectedCount = if (obj["expected_count"].nonNullOrNull() != null) {
                        obj.strictIntField("expected_count")?.takeIf { it >= 1 }
                            ?: return problem("invalid_arguments", "exact_edit 'expected_count' must be a positive integer.")
                    } else {
                        1
                    }
                    replacements.add(ExactReplacement(oldText, newText, expectedCount))
                }
                guardedMutation(guardCheck) {
                    fromProviderResult(platform.exactReplaceFile(path, expectedSha256, replacements, owner), guardCheck)
                }
            }
            "save_artifact" -> {
                val artifactId = args.stringField("artifact_id")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "save_artifact requires non-empty string field 'artifact_id'.")
                val path = args.stringField("path")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "save_artifact requires non-empty string field 'path'.")
                val overwrite = if (args["overwrite"].nonNullOrNull() != null) {
                    args.strictBooleanField("overwrite")
                        ?: return problem("invalid_arguments", "save_artifact 'overwrite' must be a boolean.")
                } else {
                    false
                }
                guardedMutation(guardCheck) {
                    fromProviderResult(platform.saveArtifact(artifactId, path, overwrite, owner), guardCheck)
                }
            }
            "read_artifact" -> {
                val artifactId = args.stringField("artifact_id")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "read_artifact requires non-empty string field 'artifact_id'.")
                guarded(guardCheck) { fromProviderResult(platform.readArtifact(artifactId)) }
            }
            "browser_history" -> {
                val direction = args.stringField("direction")?.takeIf { it == "back" || it == "forward" }
                    ?: return problem("invalid_arguments", "browser_history requires 'direction' set to 'back' or 'forward'.")
                guardedMutation(guardCheck) { fromProviderResult(platform.cdpHistory(direction), guardCheck) }
            }
            "browser_eval" -> {
                val code = args.stringField("code")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "browser_eval requires non-empty string field 'code'.")
                guardedMutation(guardCheck) { fromProviderResult(platform.cdpEval(code), guardCheck) }
            }
            "browser_dialog" -> {
                val accept = args.strictBooleanField("accept")
                    ?: return problem("invalid_arguments", "browser_dialog requires boolean field 'accept'.")
                guardedMutation(guardCheck) { fromProviderResult(platform.cdpDialog(accept, args.stringField("prompt_text")), guardCheck) }
            }
            "browser_upload" -> {
                val selector = args.stringField("selector")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "browser_upload requires non-empty string field 'selector'.")
                val path = args.stringField("path")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "browser_upload requires non-empty string field 'path'.")
                guardedMutation(guardCheck) { fromProviderResult(platform.cdpUpload(selector, path), guardCheck) }
            }
            "browser_wait_for" -> {
                val selector = args.stringField("selector")?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "browser_wait_for requires non-empty string field 'selector'.")
                val timeoutMs = if (args["timeout_ms"].nonNullOrNull() != null) {
                    args.strictLongField("timeout_ms")?.takeIf { it >= 1L }
                        ?: return problem("invalid_arguments", "browser_wait_for 'timeout_ms' must be a positive integer.")
                } else {
                    5_000L
                }
                guarded(guardCheck) { fromProviderResult(platform.cdpWaitFor(selector, timeoutMs.coerceIn(100L, 30_000L))) }
            }
            "list_apps" -> guarded(guardCheck) {
                coreAnswer(finishedSteps = 1, of = 1) {
                    put("apps", buildJsonArray {
                        platform.listApps().forEach { (label, pkg) ->
                            add(buildJsonObject {
                                put("label", label)
                                put("package", pkg)
                            })
                        }
                    })
                }
            }
            "launch_app" -> {
                val target = (args.stringField("name") ?: args.stringField("package"))?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "launch_app requires non-empty string field 'name' or 'package'.")
                guardedMutation(guardCheck) { fromProviderResult(platform.launchApp(target, owner), guardCheck) }
            }
            "volume_get" -> guarded(guardCheck) { wrapPlatformStatus(platform.volumeAction("get", null, owner), "Could not read volume.") }
            "volume_set" -> {
                val value = args.strictIntField("value")
                    ?: return problem("invalid_arguments", "volume_set requires integer field 'value'.")
                guardedMutation(guardCheck) { wrapPlatformStatus(platform.volumeAction("set", value, owner), "Could not set volume.") }
            }
            "volume_up" -> guardedMutation(guardCheck) { wrapPlatformStatus(platform.volumeAction("up", null, owner), "Could not raise volume.") }
            "volume_down" -> guardedMutation(guardCheck) { wrapPlatformStatus(platform.volumeAction("down", null, owner), "Could not lower volume.") }
            "mute" -> guardedMutation(guardCheck) { wrapPlatformStatus(platform.volumeAction("mute", null, owner), "Could not mute volume.") }
            "unmute" -> guardedMutation(guardCheck) { wrapPlatformStatus(platform.volumeAction("unmute", null, owner), "Could not unmute volume.") }
            "settings" -> {
                val section = (args.stringField("section") ?: args.stringField("target"))?.takeIf(String::isNotBlank)
                    ?: return problem("invalid_arguments", "settings requires non-empty string field 'section' or 'target'.")
                guardedMutation(guardCheck) {
                    val res = platform.openSettings(section, owner)
                    if (res.code == "operation_cancelled" || !guardCheck()) stopped()
                    else if (res.ok) coreAnswer(finishedSteps = 1, of = 1) { put("section", section) }
                    else problem(res.code, res.message ?: "Could not open settings.")
                }
            }
            "datetime" -> guarded(guardCheck) {
                coreAnswer(finishedSteps = 1, of = 1) {
                    put("iso", ZonedDateTime.now().format(DateTimeFormatter.ISO_OFFSET_DATE_TIME))
                }
            }
            else -> problem("unsupported_system_action", "System action '$action' is not supported on Android.")
        }
    }

    suspend fun executePlayback(
        action: String,
        player: String?,
        volumePercent: Int?,
        guardCheck: () -> Boolean = { true },
        owner: PhoneControlEffectOwner? = null,
    ): JsonObject = playback.execute(action, player, volumePercent, guardCheck, owner)

    suspend fun executeNative(
        calls: JsonArray,
        owner: PhoneControlEffectOwner,
        guardCheck: () -> Boolean = { true },
    ): JsonObject {
        val results = mutableListOf<JsonElement>()
        var finished = 0
        var firstProblem: String? = null
        for (entry in calls) {
            if (!guardCheck()) return stopped(finished, calls.size, results)
            val call = entry.jsonObjectOrNull() ?: continue
            val name = call.stringField("name").orEmpty().lowercase()
            val args = call["args"].jsonObjectOrNull() ?: JsonObject(emptyMap())
            val result = when (name) {
                "focus_app", "launch_app" -> {
                    val target = (args.stringField("name") ?: args.stringField("package"))?.takeIf(String::isNotBlank)
                    if (target == null) {
                        problem("invalid_arguments", "$name requires non-empty string field 'name' or 'package'.")
                    } else {
                        guardedMutation(guardCheck) { fromProviderResult(platform.launchApp(target, owner), guardCheck) }
                    }
                }
                "screenshot" -> guardedElement(guardCheck) { eyes.handleCall("eyes.picture", args) }
                "read_text" -> guardedElement(guardCheck) { eyes.handleCall("eyes.page_text", args) }
                "clipboard" -> guarded(guardCheck) { fromProviderResult(platform.systemQuery("clipboard", "text")) }
                "open_url" -> executeOpenUrl(args.stringField("url").orEmpty(), guardCheck, owner)
                "key" -> guardedMutation(guardCheck) {
                    val res = platform.sendKeys(args.stringField("keys").orEmpty(), 60L)
                    if (res.code == "operation_cancelled" || !guardCheck()) stopped()
                    else if (res.ok) coreAnswer(finishedSteps = 1, of = 1)
                    else problem(res.code, res.message ?: "Key input failed.")
                }
                "shell" -> executeProgram(
                    args.stringField("command") ?: args.stringField("source").orEmpty(),
                    DEFAULT_NATIVE_SHELL_TIMEOUT_MS,
                    owner,
                    guardCheck,
                )
                else -> problem(
                    "unsupported_native_call",
                    "Native call '$name' is not available on Android.",
                )
            }
            val resultObj = result.jsonObjectOrNull()
            val status = resultObj?.stringField("status")
            if (status == "stopped") return stopped(finished, calls.size, results)
            val ok = status != "problem"
            if (ok) {
                finished += 1
            } else if (firstProblem == null) {
                firstProblem = resultObj.stringField("problem") ?: "Native call '$name' failed."
            }
            results.add(buildJsonObject {
                put("name", name)
                put("result", result)
            })
        }
        return coreAnswer(
            finishedSteps = finished,
            of = calls.size,
            problem = firstProblem,
        ) {
            put("calls", JsonArray(results))
        }
    }

    private suspend fun awaitReady(guardCheck: () -> Boolean): Boolean =
        awaitInputReadyLoop(isCancelled = { !guardCheck() }, isInputHeld = isInputHeld)

    private suspend inline fun guardedMutation(
        noinline guardCheck: () -> Boolean,
        block: suspend () -> JsonObject,
    ): JsonObject = if (!awaitReady(guardCheck)) stopped() else block()

    private inline fun guarded(guardCheck: () -> Boolean, block: () -> JsonObject): JsonObject =
        if (!guardCheck()) stopped() else block()

    private inline fun guardedElement(guardCheck: () -> Boolean, block: () -> JsonElement): JsonElement =
        if (!guardCheck()) stopped() else block()

    private fun stopped(finished: Int = 0, of: Int = 1, calls: List<JsonElement>? = null): JsonObject =
        coreAnswer(finishedSteps = finished, of = of, stoppedBecause = "withdrawn") {
            if (calls != null) put("calls", JsonArray(calls))
        }

    private fun wrapPlatformStatus(raw: JsonObject, fallbackError: String): JsonObject {
        if (raw.stringField("code") == "operation_cancelled") return stopped()
        val ok = raw.booleanField("ok") ?: (raw.stringField("status") == "done")
        val problemMsg = if (ok) {
            null
        } else {
            raw.stringField("problem") ?: raw.stringField("error") ?: fallbackError
        }
        return coreAnswer(
            finishedSteps = if (ok) 1 else 0,
            of = 1,
            problem = problemMsg,
        ) {
            raw.forEach { (k, v) ->
                if (k != "ok" && k != "status" && k != "finished_steps" && k != "of" && k != "problem") {
                    put(k, v)
                }
            }
        }
    }

    private fun fromProviderResult(res: AndroidProviderResult, guardCheck: () -> Boolean = { true }): JsonObject =
        when (res) {
            is AndroidProviderResult.Success -> coreAnswer(finishedSteps = 1, of = 1) {
                res.data.forEach { (k, v) -> put(k, v) }
            }
            is AndroidProviderResult.Failure ->
                if (res.code == "operation_cancelled" || !guardCheck()) stopped() else problem(res.code, res.message)
        }

    private fun problem(code: String, message: String): JsonObject =
        coreAnswer(finishedSteps = 0, of = 1, problem = message) {
            put("code", code)
        }

    private companion object {
        const val DEFAULT_MAX_FILE_CHARS = 64_000
        const val DEFAULT_NATIVE_SHELL_TIMEOUT_MS = 30_000L
    }
}
