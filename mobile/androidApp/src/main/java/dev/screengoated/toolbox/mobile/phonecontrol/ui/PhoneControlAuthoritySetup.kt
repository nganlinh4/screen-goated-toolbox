package dev.screengoated.toolbox.mobile.phonecontrol.ui

import android.os.Bundle
import androidx.lifecycle.lifecycleScope
import dev.screengoated.toolbox.mobile.R
import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog
import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlService
import dev.screengoated.toolbox.mobile.phonecontrol.authority.PhoneControlProtectedCheckpointRegistry
import dev.screengoated.toolbox.mobile.phonecontrol.provider.privileged.RootCommandBridge
import dev.screengoated.toolbox.mobile.phonecontrol.provider.privileged.SgtAdbCommandBridge
import dev.screengoated.toolbox.mobile.phonecontrol.showPhoneControlToast
import kotlinx.coroutines.launch

// Optional elevated-authority modes of the coordinator: SGT ADB, Shizuku and root
// setup, forgetting the SGT ADB pairing, and cancelling a pending setup.

internal fun PhoneControlActivity.startShizukuSetup(savedState: Bundle?) {
    if (resumeCaptureBeforeAuthoritySetup()) return
    shizukuSetup = PhoneControlShizukuSetupCoordinator(
        activity = this,
        externalStep = userSteps.settings,
        permissionStep = userSteps.shizuku,
        launchExternal = settingsLauncher::launch,
        finishActivity = ::finish,
    ).also { coordinator -> coordinator.start(savedState) }
}

internal fun PhoneControlActivity.startSgtAdbSetup() {
    if (resumeCaptureBeforeAuthoritySetup()) return
    sgtAdbSetup = PhoneControlSgtAdbSetupCoordinator(
        activity = this,
        externalStep = userSteps.settings,
        launchExternal = settingsLauncher::launch,
        finishActivity = ::finish,
    ).also(PhoneControlSgtAdbSetupCoordinator::start)
}

internal fun PhoneControlActivity.requestRootAuthorization() {
    if (resumeCaptureBeforeAuthoritySetup()) return
    lifecycleScope.launch {
        if (!userSteps.root.begin()) return@launch
        val state = try {
            RootCommandBridge.requestAuthorization().state
        } finally {
            userSteps.root.finish()
        }
        PhoneControlLog.i(AUTHORITY_TAG, "optional_setup_result provider=root state=${state.wireName}")
        finish()
    }
}

/** A suspended capture must resume before any authority setup may take the foreground. */
private fun PhoneControlActivity.resumeCaptureBeforeAuthoritySetup(): Boolean {
    if (!PhoneControlService.captureSuspended) return false
    PhoneControlLog.i(AUTHORITY_TAG, "authority_setup_deferred reason=protected_checkpoint")
    if (PhoneControlProtectedCheckpointRegistry.freshProjectionRequired()) {
        startActivity(PhoneControlActivity.resumeCaptureIntent(this))
    }
    finish()
    return true
}

internal fun PhoneControlActivity.forgetSgtAdbPairing() {
    val activity = this
    lifecycleScope.launch {
        val forgotten = SgtAdbCommandBridge.forget(activity)
        if (forgotten) {
            PhoneControlPowerPreferences.save(activity, PhoneControlPowerChoice.STANDARD)
            PhoneControlService.clearAuthoritySetup(
                activity,
                PhoneControlPowerChoice.SGT_ADB.elevatedProviderId,
            )
        }
        activity.showPhoneControlToast(
            if (forgotten) {
                R.string.phone_control_sgt_adb_forgotten_toast
            } else {
                R.string.phone_control_sgt_adb_forget_failed_toast
            },
        )
        PhoneControlLog.i(AUTHORITY_TAG, "sgt_adb_forget completed=$forgotten")
        finish()
    }
}

internal fun PhoneControlActivity.cancelAuthoritySetup() {
    PhoneControlPowerPreferences.save(this, PhoneControlPowerChoice.STANDARD)
    PhoneControlService.clearAuthoritySetup(this)
    PhoneControlLog.i(AUTHORITY_TAG, "authority_setup_result pending=false reason=user_cancelled")
    finish()
}

private const val AUTHORITY_TAG = "SGTPhoneControlActivation"
