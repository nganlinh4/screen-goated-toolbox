package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.INPUT_HELD_CODE
import dev.screengoated.toolbox.mobile.phonecontrol.tools.AndroidSystemNavigationKey
import kotlinx.serialization.json.JsonObject

internal data class PointerStepResult(
    val outcome: SingleStepOutcome,
    val expectedEditor: AccessibilityElement? = null,
    val preClickFocusedEditors: List<AccessibilityElement> = emptyList(),
    val tappedPixelPoint: Pair<Int, Int>? = null,
    val originalPackageName: String? = null,
    val originalWindowId: Long? = null,
    val originalDisplayId: Int? = null,
)

/**
 * Verifies foreground recipient identity across holds and provider-returned
 * `input_held` retries, binding untargeted edits and keys to the initially
 * verified recipient so pauses can never redirect input to another app, window,
 * or editor.
 */
internal class AndroidHostHandsInput(
    private val platform: HandsPlatform,
    private val gestures: AndroidHostHandsGestures,
    private val isCancelled: (PhoneControlEffectOwner) -> Boolean,
    private val focusTarget: suspend (
        WireTarget,
        PhoneControlEffectOwner,
        ActionExecutionContext,
        MutableList<CoreResolvedTargetInfo>,
    ) -> PointerStepResult,
) {
    private sealed interface VerifyAdmitResult<out T> {
        data class Ready<T>(val value: T) : VerifyAdmitResult<T>
        data class Failed(val outcome: SingleStepOutcome) : VerifyAdmitResult<Nothing>
    }

    suspend fun runTypeStep(
        action: JsonObject,
        parsedTarget: WireTarget,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
        resolvedTargets: MutableList<CoreResolvedTargetInfo>,
    ): SingleStepOutcome {
        val text = action.stringField("text").orEmpty()
        val replace = action.booleanField("replace") ?: false
        var focusExpectation: TargetedFocusExpectation? = null
        if (parsedTarget.isGiven) {
            val preCheck = verifyTargetAppAndEditor(platform, context.expectedApp, checkFocusedField = false)
            if (preCheck is TargetAppCheck.Mismatch) {
                return SingleStepOutcome(false, preCheck.code, preCheck.reason)
            }
            val focus = focusTarget(parsedTarget, owner, context, resolvedTargets)
            if (!focus.outcome.ok) return focus.outcome
            focusExpectation = TargetedFocusExpectation(
                expectedEditor = focus.expectedEditor,
                tappedPixelPoint = focus.tappedPixelPoint,
                preClickFocusedEditors = focus.preClickFocusedEditors,
                originalPackageName = focus.originalPackageName,
                originalWindowId = focus.originalWindowId,
                originalDisplayId = focus.originalDisplayId,
            )
        }
        val initialCheck = verifyTargetAppAndEditor(
            platform,
            context.expectedApp,
            checkFocusedField = true,
            focusExpectation = focusExpectation,
            requireFocusedEditor = true,
        )
        if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
        if (initialCheck is TargetAppCheck.Mismatch) {
            return SingleStepOutcome(false, initialCheck.code, initialCheck.reason)
        }
        val initialOk = initialCheck as TargetAppCheck.Ok
        val finalExpectation = if (parsedTarget.isGiven) {
            TargetedFocusExpectation(
                expectedEditor = initialOk.focusedEditor,
                tappedPixelPoint = focusExpectation?.tappedPixelPoint,
                preClickFocusedEditors = focusExpectation?.preClickFocusedEditors.orEmpty(),
                originalPackageName = focusExpectation?.originalPackageName,
                originalWindowId = focusExpectation?.originalWindowId,
                originalDisplayId = focusExpectation?.originalDisplayId,
            )
        } else {
            pinRecipientFrom(initialOk)
        }
        return verifyAndDispatchInput(
            owner = owner,
            initialExpectation = finalExpectation,
            verify = { activeExpectation ->
                when (
                    val finalCheck = verifyTargetAppAndEditor(
                        platform,
                        context.expectedApp,
                        checkFocusedField = true,
                        focusExpectation = activeExpectation,
                        requireVerifiedRecipient = true,
                        requireFocusedEditor = true,
                    )
                ) {
                    is TargetAppCheck.Mismatch ->
                        VerifyAdmitResult.Failed(SingleStepOutcome(false, finalCheck.code, finalCheck.reason))
                    is TargetAppCheck.Ok -> VerifyAdmitResult.Ready(finalCheck)
                }
            },
            pinRecipient = ::pinRecipientFrom,
            dispatch = { okCheck ->
                platform.typeText(
                    text,
                    replace = replace,
                    expectedSurface = okCheck.surface,
                    expectedTarget = okCheck.focusedEditorTarget,
                )
            },
        )
    }

    suspend fun runKeyStep(
        kind: String,
        action: JsonObject,
        owner: PhoneControlEffectOwner,
        context: ActionExecutionContext,
    ): SingleStepOutcome {
        val keys = action.stringField("keys").orEmpty()
        val durationMs = action.longField("duration_ms") ?: if (kind == "hold_key") 400L else 60L
        val systemNav = isSystemNavigationKey(keys)
        var initialExpectation: TargetedFocusExpectation? = null
        if (!systemNav) {
            val initialCheck = verifyTargetAppAndEditor(
                platform,
                context.expectedApp,
                checkFocusedField = true,
            )
            if (isCancelled(owner)) return SingleStepOutcome(false, "stopped", "withdrawn")
            if (initialCheck is TargetAppCheck.Mismatch) {
                return SingleStepOutcome(false, initialCheck.code, initialCheck.reason)
            }
            initialExpectation = pinRecipientFrom(initialCheck as TargetAppCheck.Ok)
        }
        return verifyAndDispatchInput(
            owner = owner,
            initialExpectation = initialExpectation,
            verify = { activeExpectation ->
                if (!systemNav) {
                    when (
                        val finalCheck = verifyTargetAppAndEditor(
                            platform,
                            context.expectedApp,
                            checkFocusedField = true,
                            focusExpectation = activeExpectation,
                            requireVerifiedRecipient = true,
                        )
                    ) {
                        is TargetAppCheck.Mismatch ->
                            VerifyAdmitResult.Failed(SingleStepOutcome(false, finalCheck.code, finalCheck.reason))
                        is TargetAppCheck.Ok -> VerifyAdmitResult.Ready(finalCheck)
                    }
                } else {
                    VerifyAdmitResult.Ready(null)
                }
            },
            pinRecipient = { okCheck -> okCheck?.let(::pinRecipientFrom) },
            dispatch = { okCheck ->
                platform.sendKeys(
                    keys,
                    durationMs,
                    expectedSurface = okCheck?.surface,
                    expectedTarget = okCheck?.focusedEditorTarget,
                )
            },
        )
    }

    private suspend fun <T> verifyAndDispatchInput(
        owner: PhoneControlEffectOwner,
        initialExpectation: TargetedFocusExpectation? = null,
        verify: suspend (TargetedFocusExpectation?) -> VerifyAdmitResult<T>,
        pinRecipient: (T) -> TargetedFocusExpectation? = { null },
        dispatch: suspend (T) -> ActionOutcome,
    ): SingleStepOutcome {
        var pinnedExpectation = initialExpectation
        while (true) {
            val value = when (
                val admitted = verifyAndAdmitInput(owner) {
                    when (val verified = verify(pinnedExpectation)) {
                        is VerifyAdmitResult.Failed -> verified
                        is VerifyAdmitResult.Ready -> {
                            if (pinnedExpectation == null) {
                                pinnedExpectation = pinRecipient(verified.value)
                            }
                            verified
                        }
                    }
                }
            ) {
                is VerifyAdmitResult.Failed -> return admitted.outcome
                is VerifyAdmitResult.Ready -> admitted.value
            }
            val res = dispatch(value)
            if (res.code == INPUT_HELD_CODE && res.certainty == HandsEffectCertainty.PROVEN_NO_EFFECT) {
                continue
            }
            return if (res.code == "operation_cancelled" || isCancelled(owner)) {
                SingleStepOutcome(false, "stopped", "withdrawn")
            } else {
                SingleStepOutcome(res.ok, res.code, res.message)
            }
        }
    }

    private suspend fun <T> verifyAndAdmitInput(
        owner: PhoneControlEffectOwner,
        verify: suspend () -> VerifyAdmitResult<T>,
    ): VerifyAdmitResult<T> {
        while (true) {
            if (gestures.awaitInputReadyStatus(owner) == InputReadiness.CANCELLED) {
                return VerifyAdmitResult.Failed(SingleStepOutcome(false, "stopped", "withdrawn"))
            }
            val verified = verify()
            if (isCancelled(owner)) {
                return VerifyAdmitResult.Failed(SingleStepOutcome(false, "stopped", "withdrawn"))
            }
            if (verified is VerifyAdmitResult.Failed) return verified
            when (gestures.awaitInputReadyStatus(owner)) {
                InputReadiness.CANCELLED ->
                    return VerifyAdmitResult.Failed(SingleStepOutcome(false, "stopped", "withdrawn"))
                InputReadiness.RESUMED_AFTER_HOLD -> continue
                InputReadiness.READY -> return verified
            }
        }
    }

    private fun isSystemNavigationKey(keys: String): Boolean {
        val normalized = when (keys.trim().lowercase()) {
            "nav_back" -> "back"
            "nav_home" -> "home"
            else -> keys.trim().lowercase()
        }
        return AndroidSystemNavigationKey.entries.any { it.wireName == normalized }
    }
}
