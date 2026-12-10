package dev.screengoated.toolbox.mobile.updater

import android.app.Activity

internal fun tryStartPlayUpdate(start: () -> Boolean): Boolean = runCatching(start).getOrDefault(false)

/** Maps the flexible-update consent screen's result code to the user's answer. */
internal fun playConsentOutcome(resultCode: Int): AppUpdateConsent = when (resultCode) {
    Activity.RESULT_OK -> AppUpdateConsent.ACCEPTED
    Activity.RESULT_CANCELED -> AppUpdateConsent.DECLINED
    else -> AppUpdateConsent.FAILED
}
