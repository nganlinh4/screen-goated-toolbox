package dev.screengoated.toolbox.mobile.updater

import android.app.Activity
import com.google.android.play.core.install.model.ActivityResult
import org.junit.Assert.assertEquals
import org.junit.Test

class PlayConsentOutcomeTest {
    @Test fun consentResultCodesMapToTheUsersAnswer() {
        assertEquals(AppUpdateConsent.ACCEPTED,playConsentOutcome(Activity.RESULT_OK))
        assertEquals(AppUpdateConsent.DECLINED,playConsentOutcome(Activity.RESULT_CANCELED))
        assertEquals(AppUpdateConsent.FAILED,playConsentOutcome(ActivityResult.RESULT_IN_APP_UPDATE_FAILED))
    }
}
