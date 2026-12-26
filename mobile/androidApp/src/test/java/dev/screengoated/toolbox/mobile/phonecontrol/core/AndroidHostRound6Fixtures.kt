package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityActionOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTargetAuthority
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityTextTarget
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AndroidSurfaceIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.GuardedDispatchResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.OwnedAccessibilityEffect
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.cancelledBeforeDispatch
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.dispatchAccessibilityActionGuarded
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.inputHeldBeforeDispatch
import dev.screengoated.toolbox.mobile.phonecontrol.result.EffectCertainty
import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertTrue

internal data class KeySendRecord(
    val keys: String,
    val expectedSurface: AndroidSurfaceIdentity?,
    val expectedTarget: PhoneControlTargetIdentity? = null,
)

internal fun focusedTargetFrom(
    obs: AccessibilityObservation?,
    surface: AndroidSurfaceIdentity?,
): AccessibilityProviderResult<AccessibilityTextTarget> {
    val el = obs?.elements?.firstOrNull { it.focused }
        ?: return AccessibilityProviderResult.Failure("focused_editor_unavailable", "missing", true, true)
    if (surface != null && (el.target.windowId != surface.windowId || el.target.displayId != surface.displayId)) {
        return AccessibilityProviderResult.Failure("stale_target", "surface changed", true, true)
    }
    return AccessibilityProviderResult.Success(
        AccessibilityTextTarget(el.id, el.target, AccessibilityTargetAuthority.ROUTINE, el.isProtected),
    )
}

internal class Round6Platform(
    var observation: AccessibilityObservation?,
) : HandsPlatform by FakeHandsPlatform(observation = observation) {
    val typeWrites = mutableListOf<TypeWriteRecord>()
    val keySends = mutableListOf<KeySendRecord>()
    var onObserve: (suspend () -> AccessibilityObservation?)? = null
    var onTypeText: (suspend (String, Boolean, AndroidSurfaceIdentity?, PhoneControlTargetIdentity?) -> ActionOutcome)? = null
    var onSendKeys: (suspend (String, AndroidSurfaceIdentity?, PhoneControlTargetIdentity?) -> ActionOutcome)? = null

    fun recordWrite(
        text: String,
        replace: Boolean,
        surface: AndroidSurfaceIdentity?,
        target: PhoneControlTargetIdentity?,
    ) {
        synchronized(typeWrites) {
            typeWrites += TypeWriteRecord(text, replace, surface, target)
        }
    }

    fun recordKey(
        keys: String,
        surface: AndroidSurfaceIdentity?,
        target: PhoneControlTargetIdentity? = null,
    ) {
        synchronized(keySends) {
            keySends += KeySendRecord(keys, surface, target)
        }
    }

    override fun listApps(): List<Pair<String, String>> = listOf(
        "Example App" to ROUND5_APP_PKG,
        "Other App" to ROUND5_OTHER_PKG,
    )

    override suspend fun observe(): AccessibilityObservation? =
        onObserve?.invoke() ?: observation

    override suspend fun typeText(
        text: String,
        replace: Boolean,
        expectedSurface: AndroidSurfaceIdentity?,
    ): ActionOutcome = typeText(text, replace, expectedSurface, expectedTarget = null)

    override suspend fun typeText(
        text: String,
        replace: Boolean,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome = onTypeText?.invoke(text, replace, expectedSurface, expectedTarget)
        ?: run {
            recordWrite(text, replace, expectedSurface, expectedTarget)
            ActionOutcome(true, "ok")
        }

    override suspend fun sendKeys(
        keys: String,
        durationMs: Long,
        expectedSurface: AndroidSurfaceIdentity?,
    ): ActionOutcome = sendKeys(keys, durationMs, expectedSurface, expectedTarget = null)

    override suspend fun sendKeys(
        keys: String,
        durationMs: Long,
        expectedSurface: AndroidSurfaceIdentity?,
        expectedTarget: PhoneControlTargetIdentity?,
    ): ActionOutcome = onSendKeys?.invoke(keys, expectedSurface, expectedTarget)
        ?: run {
            recordKey(keys, expectedSurface, expectedTarget)
            ActionOutcome(true, "ok")
        }
}

internal suspend fun runGuardedFillCallback(
    writes: AtomicInteger,
    isInputHeld: () -> Boolean,
    pauseFirst: (() -> Unit)? = null,
): AccessibilityProviderResult<AccessibilityActionOutcome> {
    val effect = OwnedAccessibilityEffect.begin()
    return try {
        pauseFirst?.invoke()
        val accepted = when (
            val guarded = dispatchAccessibilityActionGuarded(effect, isInputHeld) {
                writes.incrementAndGet()
                true
            }
        ) {
            GuardedDispatchResult.Cancelled -> return cancelledBeforeDispatch()
            GuardedDispatchResult.Held -> return inputHeldBeforeDispatch()
            is GuardedDispatchResult.Dispatched -> guarded.accepted
        }
        AccessibilityProviderResult.Success(
            AccessibilityActionOutcome(
                code = if (accepted) "ok" else "action_rejected",
                generation = 1L,
                effect = if (accepted) EffectCertainty.VERIFIED else EffectCertainty.PROVEN_NO_EFFECT,
                snapshotInvalidated = accepted,
                freshObservationRequired = accepted,
            ),
        )
    } finally {
        effect.close()
    }
}

internal fun runAcrossHold(
    hands: AndroidHostHands,
    platform: Round6Platform,
    held: CountDownLatch,
    switchedObs: AccessibilityObservation,
    call: String,
    work: JsonObject,
    label: String,
): JsonObject {
    val done = CountDownLatch(1)
    val ansRef = AtomicReference<JsonObject?>(null)
    val worker = thread {
        ansRef.set(executeHands(hands, gen = 1L, call = call, work = work))
        done.countDown()
    }
    assertTrue("$label did not enter hold", held.await(2, TimeUnit.SECONDS))
    Thread.sleep(60)
    platform.observation = switchedObs
    hands.handleCall("hands.hold_input", buildJsonObject { put("held", false) })
    assertTrue("$label did not finish after release", done.await(2, TimeUnit.SECONDS))
    worker.join(1_000)
    return ansRef.get()!!
}
