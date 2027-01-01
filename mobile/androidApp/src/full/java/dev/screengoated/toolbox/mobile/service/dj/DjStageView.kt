package dev.screengoated.toolbox.mobile.service.dj

import android.view.View
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView

internal sealed interface DjStage {
    data object Opening : DjStage
    data object Open : DjStage

    /** The page is not on the phone yet, and there is no internet. */
    data object NoPage : DjStage
}

/** May the big download begin? */
internal data class DjQuestion(val megabytes: Int, val onMobileData: Boolean)

@Composable
internal fun DjStageView(
    stage: DjStage,
    words: DjWords,
    asked: DjQuestion?,
    page: View,
    onLook: (dark: Boolean) -> Unit,
    onAgain: () -> Unit,
    onAnswer: (fetch: Boolean) -> Unit,
) {
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    LaunchedEffect(dark) { onLook(dark) }
    Box(
        modifier = Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface).testTag("dj-screen"),
        contentAlignment = Alignment.Center,
    ) {
        AndroidView(factory = { page }, modifier = Modifier.fillMaxSize())
        when (stage) {
            DjStage.Open -> Unit
            DjStage.Opening -> CircularProgressIndicator()
            DjStage.NoPage -> Column(
                modifier = Modifier.padding(32.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(20.dp),
            ) {
                Text(words.noPage, color = MaterialTheme.colorScheme.onSurface, textAlign = TextAlign.Center)
                Button(onClick = onAgain) { Text(words.again) }
            }
        }
    }
    if (asked != null) FetchDialog(words, asked, onAnswer)
}

@Composable
private fun FetchDialog(words: DjWords, asked: DjQuestion, onAnswer: (fetch: Boolean) -> Unit) {
    AlertDialog(
        onDismissRequest = { onAnswer(false) },
        title = { Text(words.fetchTitle) },
        text = {
            val about = words.fetchText.replace("{}", asked.megabytes.toString())
            Text(if (asked.onMobileData) "$about\n\n${words.fetchOnMobileData}" else about)
        },
        confirmButton = { Button(onClick = { onAnswer(true) }) { Text(words.fetch) } },
        dismissButton = { TextButton(onClick = { onAnswer(false) }) { Text(words.later) } },
    )
}
