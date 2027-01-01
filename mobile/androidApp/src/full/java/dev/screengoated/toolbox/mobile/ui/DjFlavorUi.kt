package dev.screengoated.toolbox.mobile.ui

import android.content.Context
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.screengoated.toolbox.mobile.R
import dev.screengoated.toolbox.mobile.service.dj.DjActivity
import dev.screengoated.toolbox.mobile.service.dj.DjWords
import dev.screengoated.toolbox.mobile.service.dj.LiveMusicDelivery
import dev.screengoated.toolbox.mobile.service.dj.LiveMusicStatus
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText

/** Opens the DJ. False when this version of the app has none. */
internal fun openDj(context: Context): Boolean {
    context.startActivity(DjActivity.intent(context))
    return true
}

/** The music engine of the DJ among the downloaded tools. */
@Composable
internal fun DjToolsCard(locale: MobileLocaleText, onHelp: (Pair<String, String>) -> Unit) {
    val context = LocalContext.current
    val delivery = remember { LiveMusicDelivery.get(context) }
    val status by delivery.status.collectAsStateWithLifecycle()
    val words = remember(locale.localeCode) { DjWords.of(locale.localeCode) }
    val current = status
    ExpressiveDialogSectionCard(accent = MaterialTheme.colorScheme.primary) {
        DownloadedToolRow(
            name = words.tool,
            icon = R.drawable.ms_album,
            statusText = when (current) {
                LiveMusicStatus.Unable -> words.unable
                LiveMusicStatus.Missing -> locale.dlDepsNotInstalled
                is LiveMusicStatus.Getting -> "${locale.dlDepsDownloading} (${current.percent}%)"
                is LiveMusicStatus.Here -> "${locale.dlDepsReady} (${formatMb(delivery.downloadBytes)} MB)"
                is LiveMusicStatus.Stopped -> words.stopped
            },
            statusColor = when (current) {
                is LiveMusicStatus.Here -> MaterialTheme.colorScheme.primary
                is LiveMusicStatus.Stopped -> MaterialTheme.colorScheme.error
                else -> MaterialTheme.colorScheme.onSurfaceVariant
            },
            accent = MaterialTheme.colorScheme.primary,
            onHelpClick = { onHelp(words.tool to words.toolHelp) },
            progressFraction = (current as? LiveMusicStatus.Getting)?.let { it.percent / 100f },
            action = when (current) {
                LiveMusicStatus.Missing, is LiveMusicStatus.Stopped ->
                    ToolAction(text = locale.dlDepsInstall, role = ToolActionRole.TONAL, onClick = delivery::get)
                is LiveMusicStatus.Here, is LiveMusicStatus.Getting ->
                    ToolAction(locale.downloader.toolDelete, ToolActionRole.DESTRUCTIVE, onClick = delivery::remove)
                LiveMusicStatus.Unable -> null
            },
        )
    }
}
