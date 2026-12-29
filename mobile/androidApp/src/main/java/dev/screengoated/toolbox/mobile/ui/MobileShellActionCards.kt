@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.screengoated.toolbox.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import dev.screengoated.toolbox.mobile.R
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.unit.dp
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText

internal val SettingsBadgeSize = 44.dp

@Composable
internal fun settingsActionTitleStyle() =
    MaterialTheme.typography.titleMedium.copy(lineBreak = LineBreak.Heading)

@Composable
internal fun SettingsActionButton(
    text: String,
    @androidx.annotation.DrawableRes icon: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    morphStyle: SettingsActionMorphStyle = SettingsActionMorphStyle.PRIORITY,
    destructive: Boolean = false,
    stackIcon: Boolean = false,
) {
    val accent = if (destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val morphProgress by animateFloatAsState(
        targetValue = if (pressed) 1f else 0f,
        animationSpec = spring(
            dampingRatio = androidx.compose.animation.core.Spring.DampingRatioMediumBouncy,
            stiffness = androidx.compose.animation.core.Spring.StiffnessMediumLow,
        ),
        label = "settings-action-morph",
    )
    val style = settingsActionTitleStyle()
    val labelHeight = with(LocalDensity.current) { style.lineHeight.toDp() * 2 }
    ExpressiveSettingsCard(
        accent = accent,
        modifier = modifier.clickable(
            interactionSource = interactionSource,
            indication = null,
            role = Role.Button,
            onClick = onClick,
        ),
    ) {
        val badge: @Composable () -> Unit = {
            MorphingShapeBadge(
                morphPair = morphStyle.pair,
                progress = morphProgress,
                containerColor = lerp(accent.copy(alpha = 0.18f), accent.copy(alpha = 0.28f), morphProgress),
                modifier = Modifier.size(SettingsBadgeSize),
            ) {
                Icon(
                    painter = painterResource(icon),
                    contentDescription = null,
                    modifier = Modifier.size(18.dp),
                    tint = accent,
                )
            }
        }
        if (stackIcon) {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(4.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                badge()
                Box(Modifier.defaultMinSize(minHeight = labelHeight), contentAlignment = Alignment.Center) {
                    Text(text, modifier = Modifier.fillMaxWidth(), style = style, textAlign = TextAlign.Center)
                }
            }
        } else {
            Row(
                modifier = Modifier.fillMaxWidth().defaultMinSize(minHeight = maxOf(48.dp, labelHeight)),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(ShellSpacing.itemGap),
            ) {
                badge()
                Text(text, modifier = Modifier.weight(1f), style = style, maxLines = 2)
            }
        }
    }
}

@Composable
internal fun OverlayOpacityCard(
    opacityPercent: Int,
    locale: MobileLocaleText,
    onOpacityChanged: (Int) -> Unit,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
) {
    ExpressiveSettingsCard(
        modifier = modifier.fillMaxWidth(),
        accent = MaterialTheme.colorScheme.secondary,
    ) {
        if (compact) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(ShellSpacing.itemGap),
            ) {
                SettingsCardTitle(
                    text = compactOverlayOpacityLabel(locale),
                    maxLines = 2,
                    modifier = Modifier.width(112.dp),
                )
                Slider(
                    value = opacityPercent.toFloat(),
                    onValueChange = { onOpacityChanged(it.toInt()) },
                    valueRange = 10f..100f,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = "$opacityPercent%",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(ShellSpacing.itemGap),
                ) {
                    SettingsCardTitle(
                        text = locale.overlayOpacityLabel,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        text = "$opacityPercent%",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Slider(
                    value = opacityPercent.toFloat(),
                    onValueChange = { onOpacityChanged(it.toInt()) },
                    valueRange = 10f..100f,
                )
            }
        }
    }
}

private fun compactOverlayOpacityLabel(locale: MobileLocaleText): String = locale.compactOverlayOpacityLabel()

@Composable
internal fun ResetDefaultsActionButton(
    locale: MobileLocaleText,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var showConfirm by remember { mutableStateOf(false) }
    val context = androidx.compose.ui.platform.LocalContext.current
    val doneMsg = locale.resetDefaultsDoneMessage()

    SettingsActionButton(
        text = locale.resetDefaultsButton,
        icon = R.drawable.ms_settings_backup_restore,
        onClick = { showConfirm = true },
        modifier = modifier,
        morphStyle = SettingsActionMorphStyle.RESET,
        destructive = true,
    )

    if (showConfirm) {
        AlertDialog(
            onDismissRequest = { showConfirm = false },
            title = { Text(locale.resetDefaultsConfirmTitle) },
            text = { Text(locale.resetDefaultsConfirmMessage) },
            confirmButton = {
                TextButton(
                    onClick = {
                        showConfirm = false
                        onClick()
                        android.widget.Toast.makeText(context, doneMsg, android.widget.Toast.LENGTH_SHORT).show()
                    },
                ) {
                    Text(locale.resetDefaultsAction)
                }
            },
            dismissButton = {
                TextButton(onClick = { showConfirm = false }) {
                    Text(locale.closeLabel)
                }
            },
        )
    }
}
