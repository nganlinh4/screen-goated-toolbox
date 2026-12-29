package dev.screengoated.toolbox.mobile.translationgummy

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText

@Composable
internal fun TranscriptControls(
    state: TranslationGummyState,
    locale: MobileLocaleText,
    onClear: () -> Unit,
) {
    if (state.transcriptReadFailed || state.transcriptWriteFailed) {
        Text(
            if (state.transcriptReadFailed) locale.transcriptLoadFailed else locale.transcriptWriteFailed,
            color = MaterialTheme.colorScheme.error,
            style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(8.dp),
        )
    }
    if (state.transcriptReadFailed) return
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = 12.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = locale.transcriptRows + " · " + state.transcripts.size,
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.labelLarge,
        )
        TextButton(onClick = onClear, enabled = state.transcripts.isNotEmpty()) {
            Text(locale.historyClearAll)
        }
    }
}
