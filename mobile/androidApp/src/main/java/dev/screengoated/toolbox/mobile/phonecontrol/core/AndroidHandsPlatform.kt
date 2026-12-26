package dev.screengoated.toolbox.mobile.phonecontrol.core

import android.content.Context
import android.content.Intent
import android.provider.Settings
import android.view.accessibility.AccessibilityNodeInfo
import dev.screengoated.toolbox.mobile.phonecontrol.authority.PhoneControlProtectedCheckpointRegistry
import dev.screengoated.toolbox.mobile.phonecontrol.capability.CapabilityState
import dev.screengoated.toolbox.mobile.phonecontrol.capability.PhoneControlProviderRegistry
import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.effect.currentPhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidAppProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidFileProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.AndroidProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.ExactReplacement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.PhoneControlArtifactStore
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionVerb
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilitySurfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.OwnedAccessibilityEffect
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.PhoneControlAccessibilityProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.cancelledBeforeDispatch
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.resolveAccessibilityNode
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.surfaceLease
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.AndroidChromeCdpProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.BrowserProviderOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.privileged.PrivilegedCommandProviderRegistry
import dev.screengoated.toolbox.mobile.phonecontrol.provider.privileged.PrivilegedCommandResult
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AndroidElevatedPointerInput
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AndroidKeySequenceParseResult
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AndroidSystemNavigationKey
import dev.screengoated.toolbox.mobile.phonecontrol.tools.PhoneControlToolJobContext
import dev.screengoated.toolbox.mobile.phonecontrol.tools.parseAndroidKeySequence
import dev.screengoated.toolbox.mobile.phonecontrol.ui.PhoneControlPowerPreferences
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull

internal class AndroidHandsPlatform(
    context: Context,
    private val cdpProvider: AndroidChromeCdpProvider?,
    artifacts: PhoneControlArtifactStore,
    private val isInputHeld: () -> Boolean = { false },
) : HandsPlatform {
    private val appContext = context.applicationContext
    private val appProvider = AndroidAppProvider(appContext)
    private val fileProvider = AndroidFileProvider(artifacts)
    private val extraOps = AndroidHandsFileAndBrowserOps(appContext, fileProvider, artifacts, cdpProvider)
    private val mediaOps = AndroidHandsMediaOps(appContext, isInputHeld)
    private val elevatedPointer = AndroidElevatedPointerInput(appContext)

    override fun modelToolsAllowed(): Boolean = PhoneControlProtectedCheckpointRegistry.modelToolsAllowed()

    override suspend fun observe(): AccessibilityObservation? =
        (PhoneControlAccessibilityProvider.observe(MAX_OBSERVE_ELEMENTS)
            as? AccessibilityProviderResult.Success)?.value

    override suspend fun actNode(targetId: Int, verb: AccessibilityActionVerb, value: String?): ActionOutcome {
        if (isInputHeld()) return inputHeldActionOutcome()
        return when (val result = PhoneControlAccessibilityProvider.act(targetId, verb, value, isInputHeld = isInputHeld)) {
            is AccessibilityProviderResult.Success -> toOutcome(result.value.code, result.value.message, result.value.effect)
            is AccessibilityProviderResult.Failure -> result.toOutcome()
        }
    }

    override suspend fun tapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float,
        y: Float,
        holdMs: Long?,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        if (isInputHeld()) return inputHeldActionOutcome()
        val primary = if (holdMs != null && holdMs > 0L) {
            PhoneControlAccessibilityProvider.swipe(
                lease, x, y, x, y, holdMs.coerceIn(50L, 10_000L), expectedVisualRevision, isInputHeld,
            )
        } else {
            PhoneControlAccessibilityProvider.click(lease, x, y, expectedVisualRevision, isInputHeld)
        }
        when (primary) {
            is AccessibilityProviderResult.Success -> if (primary.value.code == "ok") {
                return toOutcome("ok", primary.value.message, primary.value.effect)
            }
            is AccessibilityProviderResult.Failure -> if (
                mapAccessibilityCertainty(primary.code, primary.effect) != HandsEffectCertainty.PROVEN_NO_EFFECT
            ) {
                return primary.toOutcome()
            }
        }
        if (owner.isCancellationRequested) return primaryFailure(primary)
        if (isInputHeld()) return inputHeldActionOutcome()
        val elevated = elevatedPointer.tap(jobContext(owner), lease, x, y, null, holdMs)
        return elevated?.let { toOutcome(it.code, it.message, it.effect) } ?: primaryFailure(primary)
    }

    override suspend fun doubleTapPoint(
        lease: AccessibilitySurfaceLease,
        x: Float,
        y: Float,
        gapMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        if (isInputHeld()) return inputHeldActionOutcome()
        return when (
            val result = PhoneControlAccessibilityProvider.doubleClick(lease, x, y, gapMs, expectedVisualRevision, isInputHeld)
        ) {
            is AccessibilityProviderResult.Success -> toOutcome(result.value.code, result.value.message, result.value.effect)
            is AccessibilityProviderResult.Failure -> result.toOutcome()
        }
    }

    override suspend fun movePath(
        lease: AccessibilitySurfaceLease,
        points: List<Pair<Float, Float>>,
        durationMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        if (isInputHeld()) return inputHeldActionOutcome()
        return when (
            val result = PhoneControlAccessibilityProvider.movePath(
                lease,
                points,
                durationMs.coerceIn(50L, 10_000L),
                expectedVisualRevision,
                isInputHeld,
            )
        ) {
            is AccessibilityProviderResult.Success -> toOutcome(result.value.code, result.value.message, result.value.effect)
            is AccessibilityProviderResult.Failure -> result.toOutcome()
        }
    }

    override suspend fun swipe(
        lease: AccessibilitySurfaceLease,
        fromX: Float,
        fromY: Float,
        toX: Float,
        toY: Float,
        durationMs: Long,
        owner: PhoneControlEffectOwner,
        expectedVisualRevision: Long?,
    ): ActionOutcome {
        if (isInputHeld()) return inputHeldActionOutcome()
        val primary = PhoneControlAccessibilityProvider.swipe(
            lease, fromX, fromY, toX, toY, durationMs.coerceIn(50L, 10_000L), expectedVisualRevision, isInputHeld,
        )
        when (primary) {
            is AccessibilityProviderResult.Success -> if (primary.value.code == "ok") {
                return toOutcome("ok", primary.value.message, primary.value.effect)
            }
            is AccessibilityProviderResult.Failure -> if (
                mapAccessibilityCertainty(primary.code, primary.effect) != HandsEffectCertainty.PROVEN_NO_EFFECT
            ) {
                return primary.toOutcome()
            }
        }
        if (owner.isCancellationRequested) return primaryFailure(primary)
        if (isInputHeld()) return inputHeldActionOutcome()
        val elevated = elevatedPointer.swipe(jobContext(owner), lease, fromX, fromY, toX, toY, durationMs, null)
        return elevated?.let { toOutcome(it.code, it.message, it.effect) } ?: primaryFailure(primary)
    }

    override suspend fun scrollNode(targetId: Int, forward: Boolean): Boolean {
        if (isInputHeld()) return false
        val lease = PhoneControlAccessibilityProvider.currentLease(targetId) ?: return false
        val actionId = if (forward) {
            AccessibilityNodeInfo.ACTION_SCROLL_FORWARD
        } else {
            AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
        }
        val ownedEffect = OwnedAccessibilityEffect.begin()
        return try {
            val res = PhoneControlAccessibilityProvider.onServiceMain(EffectCertainty.MAY_HAVE_OCCURRED) { service ->
                PhoneControlAccessibilityProvider.validateTargetMutation(lease)?.let {
                    return@onServiceMain it
                }
                val node = resolveAccessibilityNode(service, lease)
                    ?: return@onServiceMain AccessibilityProviderResult.Failure("stale_target", "node missing", true)
                var blockedByHold = false
                val accepted = ownedEffect.dispatchBoolean {
                    if (isInputHeld()) {
                        blockedByHold = true
                        false
                    } else {
                        node.performAction(actionId)
                    }
                } ?: return@onServiceMain cancelledBeforeDispatch()
                if (blockedByHold) return@onServiceMain AccessibilityProviderResult.Success(false)
                AccessibilityProviderResult.Success(accepted)
            }
            (res as? AccessibilityProviderResult.Success)?.value == true
        } finally {
            ownedEffect.close()
        }
    }

    override suspend fun globalAction(lease: AccessibilitySurfaceLease, action: Int): ActionOutcome {
        if (isInputHeld()) return inputHeldActionOutcome()
        return when (val result = PhoneControlAccessibilityProvider.globalAction(lease, action, isInputHeld)) {
            is AccessibilityProviderResult.Success -> toOutcome(result.value.code, result.value.message, result.value.effect)
            is AccessibilityProviderResult.Failure -> result.toOutcome()
        }
    }

    override suspend fun typeText(text: String, replace: Boolean, expectedSurface: AndroidSurfaceIdentity?): ActionOutcome =
        typeText(text, replace, expectedSurface, expectedTarget = null)

    override suspend fun typeText(
        text: String,
        replace: Boolean,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome = executeAndroidTextEntry(
        text = text,
        replace = replace,
        expectedSurface = expectedSurface,
        expectedTarget = expectedTarget,
        focusedTextTarget = PhoneControlAccessibilityProvider::focusedTextTarget,
        fillTarget = { id, value ->
            PhoneControlAccessibilityProvider.act(id, AccessibilityActionVerb.FILL, value, isInputHeld = isInputHeld)
        },
        typeTextTarget = { target, value, replaceAll ->
            PhoneControlAccessibilityProvider.typeText(
                target,
                value,
                slow = false,
                pressEnter = false,
                replaceAll = replaceAll,
                isInputHeld = isInputHeld,
            )
        },
        isCancelled = { currentPhoneControlEffectOwner()?.isCancellationRequested == true },
        isInputHeld = isInputHeld,
    )

    override suspend fun sendKeys(keys: String, durationMs: Long, expectedSurface: AndroidSurfaceIdentity?): ActionOutcome =
        sendKeys(keys, durationMs, expectedSurface, expectedTarget = null)

    override suspend fun sendKeys(
        keys: String,
        durationMs: Long,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome {
        if (isInputHeld()) return inputHeldActionOutcome()
        val normalized = when (keys.trim().lowercase()) {
            "nav_back" -> "back"
            "nav_home" -> "home"
            else -> keys.trim().lowercase()
        }
        val nav = AndroidSystemNavigationKey.entries.firstOrNull { it.wireName == normalized }
        if (nav != null) {
            val obs = observe() ?: return ActionOutcome(false, "capability_unavailable", "Accessibility not ready.")
            val front = obs.windows.firstOrNull { (it.active || it.focused) && !it.controllerOwned }
                ?: return ActionOutcome(false, "surface_unavailable", "No active foreground window.")
            val lease = front.surfaceLease(obs.generation)
                ?: return ActionOutcome(false, "stale_target", "No surface lease for active window.")
            return globalAction(lease, nav.globalAction)
        }
        val parsed = when (val result = parseAndroidKeySequence(keys)) {
            is AndroidKeySequenceParseResult.Success -> result.groups
            is AndroidKeySequenceParseResult.Unsupported ->
                return ActionOutcome(false, "unsupported_key", "Key '${result.token}' is unsupported on Android.")
            is AndroidKeySequenceParseResult.Invalid ->
                return ActionOutcome(false, "invalid_key", result.message)
        }
        val target = when (val focused = PhoneControlAccessibilityProvider.focusedTextTarget(expectedSurface)) {
            is AccessibilityProviderResult.Success -> focused.value
            is AccessibilityProviderResult.Failure -> return focused.toOutcome()
        }
        if (target.isProtected) {
            return ActionOutcome(false, "password_field_blocked", "Cannot enter text into a password field.")
        }
        if (expectedTarget != null && !matchesExpectedTargetIdentity(expectedTarget, target.identity)) {
            return ActionOutcome(false, "focus_not_on_target", "Focused editor changed before key dispatch.")
        }
        if (isInputHeld()) return inputHeldActionOutcome()
        return when (val result = PhoneControlAccessibilityProvider.sendKeys(target, parsed, durationMs.coerceIn(45L, 4_000L), isInputHeld)) {
            is AccessibilityProviderResult.Success -> toOutcome(result.value.code, result.value.message, result.value.effect)
            is AccessibilityProviderResult.Failure -> result.toOutcome()
        }
    }

    override fun openUrl(url: String): AndroidProviderResult = openUrl(url, owner = null)
    override fun openUrl(url: String, owner: PhoneControlEffectOwner?): AndroidProviderResult =
        appProvider.openUrl(url, owner)
    override fun launchApp(name: String): AndroidProviderResult = launchApp(name, owner = null)
    override fun launchApp(name: String, owner: PhoneControlEffectOwner?): AndroidProviderResult =
        appProvider.launchApp(name, owner)

    override fun listApps(): List<Pair<String, String>> {
        val pm = appContext.packageManager
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        return pm.queryIntentActivities(intent, 0)
            .map { info -> info.loadLabel(pm).toString() to info.activityInfo.packageName }
            .distinctBy { it.second }
            .sortedBy { it.first.lowercase() }
    }

    override suspend fun systemQuery(domain: String, query: String): AndroidProviderResult =
        appProvider.systemQuery(domain, query)

    override fun readFileText(path: String, maxChars: Int): AndroidProviderResult =
        fileProvider.readText(path, expectedSha256 = null, maxChars = maxChars)
    override fun listFiles(path: String, kind: String?, extensions: Set<String>, sortBy: String, descending: Boolean, limit: Int) =
        extraOps.listFiles(path, kind, extensions, sortBy, descending, limit)
    override suspend fun exactReplaceFile(path: String, expectedSha256: String, replacements: List<ExactReplacement>, owner: PhoneControlEffectOwner) =
        extraOps.exactReplaceFile(path, expectedSha256, replacements, owner)
    override fun saveArtifact(artifactId: String, path: String, overwrite: Boolean, owner: PhoneControlEffectOwner) =
        extraOps.saveArtifact(artifactId, path, overwrite, owner)
    override fun readArtifact(artifactId: String) = extraOps.readArtifact(artifactId)
    override fun writeClipboard(text: String): AndroidProviderResult = writeClipboard(text, owner = null)
    override fun writeClipboard(text: String, owner: PhoneControlEffectOwner?): AndroidProviderResult =
        extraOps.writeClipboard(text, owner)
    override suspend fun cdpHistory(direction: String) = extraOps.cdpHistory(direction)
    override suspend fun cdpEval(code: String) = extraOps.cdpEval(code)
    override suspend fun cdpDialog(accept: Boolean, promptText: String?) = extraOps.cdpDialog(accept, promptText)
    override suspend fun cdpUpload(selector: String, path: String) = extraOps.cdpUpload(selector, path)
    override suspend fun cdpWaitFor(selector: String, timeoutMs: Long) = extraOps.cdpWaitFor(selector, timeoutMs)

    override fun isMusicActive(): Boolean? = mediaOps.isMusicActive()
    override fun mediaAction(action: String, volumePercent: Int?): JsonObject =
        mediaAction(action, volumePercent, owner = null)
    override fun mediaAction(action: String, volumePercent: Int?, owner: PhoneControlEffectOwner?): JsonObject =
        mediaOps.mediaAction(action, volumePercent, owner)
    override fun volumeAction(action: String, percent: Int?): JsonObject =
        volumeAction(action, percent, owner = null)
    override fun volumeAction(action: String, percent: Int?, owner: PhoneControlEffectOwner?): JsonObject =
        mediaOps.volumeAction(action, percent, owner)

    override fun openSettings(section: String): ActionOutcome = openSettings(section, owner = null)

    override fun openSettings(section: String, owner: PhoneControlEffectOwner?): ActionOutcome {
        val intentAction = when (section.lowercase()) {
            "wifi" -> Settings.ACTION_WIFI_SETTINGS
            "bluetooth" -> Settings.ACTION_BLUETOOTH_SETTINGS
            "display" -> Settings.ACTION_DISPLAY_SETTINGS
            "sound" -> Settings.ACTION_SOUND_SETTINGS
            "battery" -> Settings.ACTION_BATTERY_SAVER_SETTINGS
            "accessibility" -> Settings.ACTION_ACCESSIBILITY_SETTINGS
            "apps" -> Settings.ACTION_APPLICATION_SETTINGS
            else -> Settings.ACTION_SETTINGS
        }
        return dispatchWithEffectOwner(
            owner = owner,
            cancelled = { ActionOutcome(false, "operation_cancelled", "Cancelled before opening settings.") },
            isInputHeld = isInputHeld,
            held = ::inputHeldActionOutcome,
        ) {
            runCatching {
                appContext.startActivity(Intent(intentAction).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                ActionOutcome(true, "ok")
            }.getOrElse { ActionOutcome(false, "settings_open_failed", it.message) }
        }
    }

    override suspend fun cdpTabs(): JsonObject? {
        val cdp = cdpProvider ?: return null
        val outcome: BrowserProviderOutcome = runCatching { cdp.tabs() }.getOrNull() ?: return null
        return if (outcome.code == "ok") outcome.data else null
    }

    override suspend fun cdpSelectTab(query: String): ActionOutcome {
        val cdp = cdpProvider ?: return ActionOutcome(
            false, "capability_unavailable", "Tab selection requires an attached CDP browser session.",
        )
        val match = (cdpTabs()?.get("tabs") as? JsonArray).orEmpty()
            .mapNotNull { it as? JsonObject }
            .firstOrNull { tab ->
                (tab["title"] as? JsonPrimitive)?.contentOrNull.orEmpty().contains(query, ignoreCase = true) ||
                    (tab["url"] as? JsonPrimitive)?.contentOrNull.orEmpty().contains(query, ignoreCase = true)
            } ?: return ActionOutcome(false, "target_missing", "No matching CDP tab found for '$query'.")
        val id = (match["id"] as? JsonPrimitive)?.intOrNull
            ?: return ActionOutcome(false, "target_missing", "Matched CDP tab has no handle.")
        return dispatchSuspendWithEffectOwner(
            owner = null,
            cancelled = { ActionOutcome(false, "operation_cancelled", "Cancelled before switching tab.") },
            isInputHeld = isInputHeld,
            held = ::inputHeldActionOutcome,
        ) {
            val outcome = cdp.switchTab(id)
            ActionOutcome(outcome.code == "ok", outcome.code, outcome.data["message"]?.toString())
        }
    }

    override suspend fun cdpCloseTab(query: String?): ActionOutcome {
        val cdp = cdpProvider ?: return ActionOutcome(
            false, "capability_unavailable", "Closing tabs requires an attached CDP browser session.",
        )
        val tabs = (cdpTabs()?.get("tabs") as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
        val target = if (query.isNullOrBlank()) {
            tabs.firstOrNull { (it["active"] as? JsonPrimitive)?.booleanOrNull == true }
        } else {
            tabs.firstOrNull { tab ->
                (tab["title"] as? JsonPrimitive)?.contentOrNull.orEmpty().contains(query, ignoreCase = true) ||
                    (tab["url"] as? JsonPrimitive)?.contentOrNull.orEmpty().contains(query, ignoreCase = true)
            }
        } ?: return ActionOutcome(false, "target_missing", "No matching CDP tab to close.")
        val id = (target["id"] as? JsonPrimitive)?.intOrNull
            ?: return ActionOutcome(false, "target_missing", "Matched CDP tab has no handle.")
        return dispatchSuspendWithEffectOwner(
            owner = null,
            cancelled = { ActionOutcome(false, "operation_cancelled", "Cancelled before closing tab.") },
            isInputHeld = isInputHeld,
            held = ::inputHeldActionOutcome,
        ) {
            val outcome = cdp.closeTab(id)
            ActionOutcome(outcome.code == "ok", outcome.code, outcome.data["message"]?.toString())
        }
    }

    override suspend fun cdpNavigate(url: String): ActionOutcome {
        val cdp = cdpProvider?.takeIf(AndroidChromeCdpProvider::hasBoundTarget)
            ?: return ActionOutcome(false, "capability_unavailable", "No attached CDP tab.")
        return dispatchSuspendWithEffectOwner(
            owner = null,
            cancelled = { ActionOutcome(false, "operation_cancelled", "Cancelled before browser navigation.") },
            isInputHeld = isInputHeld,
            held = ::inputHeldActionOutcome,
        ) {
            val outcome = cdp.navigate(url)
            ActionOutcome(outcome.code == "ok", outcome.code, outcome.data["message"]?.toString())
        }
    }

    override fun selectedShellProvider(): String? =
        PhoneControlPowerPreferences.current(appContext)?.elevatedProviderId

    override suspend fun runShell(
        source: String,
        timeoutMs: Long,
        owner: PhoneControlEffectOwner,
    ): ShellCommandStatus {
        val selectedId = selectedShellProvider() ?: return ShellCommandStatus(
            ok = false,
            code = "capability_unavailable",
            message = "Shell execution requires SGT Bridge, Shizuku, or root. Standard authority has no shell provider.",
        )
        if (selectedId !in PhoneControlProviderRegistry.providersFor(appContext, "command_execution")) {
            return ShellCommandStatus(false, "capability_unavailable", "Shell authority '$selectedId' is not registered.", providerId = selectedId)
        }
        val provider = PrivilegedCommandProviderRegistry.find(selectedId)
            ?: return ShellCommandStatus(false, "capability_unavailable", "Shell provider '$selectedId' is unavailable.", providerId = selectedId)
        val readiness = provider.awaitReady(appContext)
        if (readiness.state != CapabilityState.READY) {
            return ShellCommandStatus(
                ok = false,
                code = "capability_unavailable",
                message = "Shell authority '$selectedId' is ${readiness.state.wireName}. Complete setup in the Phone Control orb first.",
                providerId = selectedId,
            )
        }
        return when (val result = provider.executeAuthorized(appContext, owner, "/system/bin/sh", listOf("-c", source), "/data/local/tmp", timeoutMs.coerceIn(500L, 120_000L))) {
            is PrivilegedCommandResult.Success -> {
                val r = result.receipt
                val exit = (r["exit_code"] as? JsonPrimitive)?.intOrNull
                val stdout = (r["stdout"] as? JsonPrimitive)?.contentOrNull
                    ?: (r["output"] as? JsonPrimitive)?.contentOrNull.orEmpty()
                val stderr = (r["stderr"] as? JsonPrimitive)?.contentOrNull.orEmpty()
                val timedOut = (r["timed_out"] as? JsonPrimitive)?.booleanOrNull == true
                val ok = !timedOut && (exit == null || exit == 0)
                ShellCommandStatus(ok, if (ok) "ok" else if (timedOut) "timeout" else "command_failed", if (ok) "ok" else "Command exited with code ${exit ?: -1}.", stdout, stderr, exit, selectedId)
            }
            is PrivilegedCommandResult.Failure -> ShellCommandStatus(false, result.code, result.message, providerId = selectedId)
        }
    }

    private fun jobContext(owner: PhoneControlEffectOwner) = PhoneControlToolJobContext(
        turnId = owner.operationId.turnId,
        jobId = owner.operationId.jobId,
        responseGeneration = owner.operationId.responseGeneration,
        effectOwner = owner,
    )

    private fun toOutcome(code: String, message: String?, effect: EffectCertainty): ActionOutcome =
        actionOutcomeOf(code, message, effect)

    private fun AccessibilityProviderResult.Failure.toOutcome(): ActionOutcome =
        toActionOutcome()

    private fun primaryFailure(primary: AccessibilityProviderResult<*>): ActionOutcome = when (primary) {
        is AccessibilityProviderResult.Success -> toOutcome(
            primary.value.let { outcome ->
                when (outcome) {
                    is dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityGestureOutcome ->
                        outcome.code
                    is dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionOutcome ->
                        outcome.code
                    else -> "gesture_rejected"
                }
            },
            null,
            EffectCertainty.PROVEN_NO_EFFECT,
        )
        is AccessibilityProviderResult.Failure -> primary.toOutcome()
    }

    private companion object {
        const val MAX_OBSERVE_ELEMENTS = 400
    }
}
