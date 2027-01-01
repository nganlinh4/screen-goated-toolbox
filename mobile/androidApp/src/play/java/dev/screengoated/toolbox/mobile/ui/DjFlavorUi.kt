package dev.screengoated.toolbox.mobile.ui

import android.content.Context
import androidx.compose.runtime.Composable
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText

/*
 * The music engine is native code that is downloaded after the install, and Play does not allow
 * that. The "Be a DJ" card stays visible and reports the feature as unsupported.
 */

/** Opens the DJ. False when this version of the app has none. */
internal fun openDj(@Suppress("UNUSED_PARAMETER") context: Context): Boolean = false

/** No-op: the Play flavor has no music engine. */
@Composable
internal fun DjToolsCard(
    @Suppress("UNUSED_PARAMETER") locale: MobileLocaleText,
    @Suppress("UNUSED_PARAMETER") onHelp: (Pair<String, String>) -> Unit,
) = Unit
