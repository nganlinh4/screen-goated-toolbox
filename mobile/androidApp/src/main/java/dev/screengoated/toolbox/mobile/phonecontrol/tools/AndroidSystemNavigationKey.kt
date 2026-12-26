package dev.screengoated.toolbox.mobile.phonecontrol.tools

import android.accessibilityservice.AccessibilityService

internal enum class AndroidSystemNavigationKey(
    val wireName: String,
    val globalAction: Int,
) {
    BACK("back", AccessibilityService.GLOBAL_ACTION_BACK),
    HOME("home", AccessibilityService.GLOBAL_ACTION_HOME),
    RECENTS("recents", AccessibilityService.GLOBAL_ACTION_RECENTS),
    NOTIFICATIONS("notifications", AccessibilityService.GLOBAL_ACTION_NOTIFICATIONS),
    QUICK_SETTINGS("quick_settings", AccessibilityService.GLOBAL_ACTION_QUICK_SETTINGS),
}
