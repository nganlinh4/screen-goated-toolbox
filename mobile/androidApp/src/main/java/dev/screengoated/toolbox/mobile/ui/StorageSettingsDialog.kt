package dev.screengoated.toolbox.mobile.ui

import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.Alignment
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import dev.screengoated.toolbox.mobile.R
import dev.screengoated.toolbox.mobile.storage.StorageUsage
import dev.screengoated.toolbox.mobile.storage.measureAppStorage
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyState
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText
import dev.screengoated.toolbox.mobile.ui.i18n.MobileStorageLocale
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map

@Composable
internal fun ToolsAndStorageActions(
    locale: MobileLocaleText,
    history: HistoryUiBundle,
    transcriptState: StateFlow<TranslationGummyState>,
    onTranscriptLimitChanged: (Int) -> Unit,
    onDownloadedToolsClick: () -> Unit,
) {
    var open by rememberSaveable { mutableStateOf(false) }
    val labels = locale.history.storage
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val style = settingsActionTitleStyle()
        val density = LocalDensity.current
        val measurer = rememberTextMeasurer()
        val space = maxWidth - ShellSpacing.cardGap
        val toolsWeight = 1.15f
        val slot = space / (1f + toolsWeight)
        val inset = ShellSpacing.innerPad * 2 + SettingsBadgeSize + ShellSpacing.itemGap
        fun fits(text: String, weight: Float): Boolean {
            val width = with(density) { (slot * weight - inset).roundToPx() }
            return width > 0 && !measurer.measure(
                text, style, maxLines = 2, constraints = Constraints.fixedWidth(width),
            ).hasVisualOverflow
        }
        // Keep both badges on the same axis when large type needs the entire card width.
        val stack = !fits(locale.shellDownloadedToolsLabel, toolsWeight) || !fits(labels.button, 1f)
        Row(
            modifier = Modifier.fillMaxWidth().height(IntrinsicSize.Min),
            horizontalArrangement = Arrangement.spacedBy(ShellSpacing.cardGap),
        ) {
            SettingsActionButton(
                text = locale.shellDownloadedToolsLabel,
                icon = R.drawable.ms_download,
                onClick = onDownloadedToolsClick,
                morphStyle = SettingsActionMorphStyle.DOWNLOADS,
                modifier = Modifier.weight(if (stack) 1f else toolsWeight).fillMaxHeight(),
                stackIcon = stack,
            )
            SettingsActionButton(
                text = labels.button,
                icon = R.drawable.ms_cleaning_services,
                onClick = { open = true },
                modifier = Modifier.weight(1f).fillMaxHeight(),
                morphStyle = SettingsActionMorphStyle.STATS,
                stackIcon = stack,
            )
        }
    }
    if (!open) return

    ExpressiveDialogSurface(
        title = labels.title,
        closeLabel = locale.closeLabel,
        icon = R.drawable.ms_cleaning_services,
        accent = MaterialTheme.colorScheme.primary,
        morphPair = SettingsActionMorphStyle.STATS.pair,
        onDismiss = { open = false },
        heightFraction = 0.88f,
        maxWidth = 900.dp,
        maxHeight = 720.dp,
    ) {
        val transcripts by remember(transcriptState) {
            transcriptState.map { TranscriptStorage(it) }.distinctUntilChanged()
        }.collectAsState(TranscriptStorage(transcriptState.value))
        val limits: @Composable () -> Unit = {
            Text(labels.limits, style = MaterialTheme.typography.titleSmall)
            StorageNote(labels.limitNote)
            StorageLimits(locale, history, transcripts, onTranscriptLimitChanged)
            if (!transcripts.unreadable) {
                StorageNote(labels.transcriptHint.replace("{gummy}", locale.appTranslationGummyTitle))
            }
        }
        val usage: @Composable () -> Unit = {
            StorageBreakdown(labels, history.state.cleanupRevision, history.state.pendingCleanups > 0, transcripts.limit) {
                open = false
                onDownloadedToolsClick()
            }
        }
        BoxWithConstraints(Modifier.fillMaxWidth().weight(1f)) {
            val spacing = Arrangement.spacedBy(ShellSpacing.itemGap)
            // Allow two phone-width panes in a short landscape window.
            if (maxWidth >= 252.dp * 2 + ShellSpacing.cardGap) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(ShellSpacing.cardGap)) {
                    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = spacing) {
                        limits()
                    }
                    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = spacing) {
                        usage()
                    }
                }
            } else {
                Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()), verticalArrangement = spacing) {
                    limits()
                    HorizontalDivider()
                    usage()
                }
            }
        }
    }
}

@Composable
private fun StorageBreakdown(
    labels: MobileStorageLocale,
    cleanupRevision: Long,
    cleanupPending: Boolean,
    transcriptLimit: Int,
    onManageTools: () -> Unit,
) {
    val context = LocalContext.current
    var generation by remember { mutableIntStateOf(0) }
    var result by remember { mutableStateOf<StorageUsage?>(null) }
    var busy by remember { mutableStateOf(true) }
    LaunchedEffect(generation, cleanupRevision, cleanupPending, transcriptLimit) {
        busy = true
        if (cleanupPending) return@LaunchedEffect
        result = measureAppStorage(context.applicationContext)
        busy = false
    }
    val usage = result
    if (usage == null) {
        StorageNote(labels.measuring)
        LinearProgressIndicator(Modifier.fillMaxWidth())
        return
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(Formatter.formatShortFileSize(context, usage.total), style = MaterialTheme.typography.headlineSmall)
        if (busy) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
    }
    StorageNote(labels.scope)
    if (usage.partial) {
        Text(labels.partial, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
    }
    for ((group, bytes) in usage.groups) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(labels.label(group), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            Text(Formatter.formatShortFileSize(context, bytes), style = MaterialTheme.typography.labelLarge)
        }
        LinearProgressIndicator(
            progress = { bytes.toFloat() / usage.total.coerceAtLeast(1).toFloat() },
            modifier = Modifier.fillMaxWidth(),
        )
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        TextButton(onClick = onManageTools) {
            Text(labels.manageTools)
        }
        TextButton(onClick = { generation++ }, enabled = !busy) {
            Icon(painterResource(R.drawable.ms_refresh), contentDescription = null)
            Text(labels.refresh)
        }
    }
}

@Composable
private fun StorageNote(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
