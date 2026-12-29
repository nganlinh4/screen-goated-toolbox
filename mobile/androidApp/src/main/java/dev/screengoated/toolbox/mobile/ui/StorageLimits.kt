package dev.screengoated.toolbox.mobile.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import dev.screengoated.toolbox.mobile.history.HistoryStorageError
import dev.screengoated.toolbox.mobile.history.MAX_HISTORY_LIMIT
import dev.screengoated.toolbox.mobile.history.MIN_HISTORY_LIMIT
import dev.screengoated.toolbox.mobile.translationgummy.MAX_TRANSCRIPT_LIMIT
import dev.screengoated.toolbox.mobile.translationgummy.MIN_TRANSCRIPT_LIMIT
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyState
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText
import kotlin.math.roundToInt

internal data class TranscriptStorage(val limit: Int, val unreadable: Boolean, val writeFailed: Boolean) {
    constructor(state: TranslationGummyState) : this(
        state.transcriptLimit, state.transcriptReadFailed, state.transcriptWriteFailed,
    )
}

@Composable
internal fun StorageLimits(
    locale: MobileLocaleText,
    history: HistoryUiBundle,
    transcripts: TranscriptStorage,
    onTranscriptLimitChanged: (Int) -> Unit,
) {
    val state = history.state
    val error = when {
        state.storageError == HistoryStorageError.LOAD_FAILED -> locale.historyLoadFailed
        state.storageUnavailable -> locale.historyStorageChanged
        state.storageError != null -> locale.historyWriteFailed
        else -> null
    }
    if (error != null) Text(error, color = MaterialTheme.colorScheme.error)
    if (!state.storageUnavailable) {
        RetentionSlider(locale.historyTitle, state.maxItems, onSave = history.onMaxItemsChanged)
        RetentionSlider(locale.history.storage.creationLimit, state.maxCreationItems, onSave = history.onMaxCreationItemsChanged)
    }
    if (transcripts.unreadable || transcripts.writeFailed) {
        val message = if (transcripts.unreadable) locale.transcriptLoadFailed else locale.transcriptWriteFailed
        Text(message, color = MaterialTheme.colorScheme.error)
    }
    if (!transcripts.unreadable) {
        RetentionSlider(
            locale.transcriptRows, transcripts.limit, MIN_TRANSCRIPT_LIMIT..MAX_TRANSCRIPT_LIMIT, onTranscriptLimitChanged,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RetentionSlider(
    label: String,
    saved: Int,
    allowed: IntRange = MIN_HISTORY_LIMIT..MAX_HISTORY_LIMIT,
    onSave: (Int) -> Unit,
) {
    // Only the thumb is local. Replacing the saved value invalidates an unfinished edit.
    var draft by remember(saved) { mutableStateOf<Float?>(null) }
    val shown = draft ?: saved.toFloat()
    val current by rememberUpdatedState(saved)
    val touch = remember { SliderTouch() }
    val interactions = remember { MutableInteractionSource() }
    Column {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(label, modifier = Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
            Text(shown.roundToInt().toString(), style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
        }
        Slider(
            interactionSource = interactions,
            thumb = {
                // Material sizes the interactive slider from its thumb slot.
                Box(Modifier.height(48.dp), contentAlignment = Alignment.Center) {
                    SliderDefaults.Thumb(interactions, thumbSize = DpSize(4.dp, 22.dp))
                }
            },
            track = { SliderDefaults.Track(it, modifier = Modifier.height(6.dp)) },
            modifier = Modifier.semantics { contentDescription = label }.pointerInput(Unit) {
                // Material also finishes an interrupted drag. Observe the release
                // before the slider consumes it, without intercepting the gesture.
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    touch.start = current
                    touch.released = false
                    do {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        if (event.changes.none { it.pressed }) {
                            touch.released = event.changes.none { it.isConsumed }
                            break
                        }
                    } while (true)
                }
            },
            value = shown,
            onValueChange = { draft = it },
            onValueChangeFinished = {
                val selected = draft?.roundToInt()?.coerceIn(allowed)
                draft = null
                if (touch.finish(saved) && selected != null && selected != saved) onSave(selected)
            },
            valueRange = allowed.first.toFloat()..allowed.last.toFloat(),
        )
    }
}

private class SliderTouch {
    var start: Int? = null
    var released = false

    fun finish(saved: Int): Boolean {
        val original = start
        start = null
        // Keyboard and accessibility edits have no pointer sequence.
        return original == null || (released && original == saved)
    }
}
