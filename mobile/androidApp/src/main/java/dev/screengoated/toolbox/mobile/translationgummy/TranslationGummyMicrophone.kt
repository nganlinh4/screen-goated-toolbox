package dev.screengoated.toolbox.mobile.translationgummy

import dev.screengoated.toolbox.mobile.capture.AudioCaptureController
import dev.screengoated.toolbox.mobile.shared.live.LiveSessionConfig
import dev.screengoated.toolbox.mobile.shared.live.SourceMode
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CancellationException

/**
 * The session microphone. As on Windows, it opens before the Live session
 * connects, so a missing or refused microphone ends the attempt without
 * spending a session; until [capture]'s `admitted` flag is set, samples and
 * levels are dropped.
 */
internal class TranslationGummyMicrophone(
    private val controller: AudioCaptureController,
    private val owner: TranslationGummyOwner,
    private val repository: TranslationGummyRepository,
) {
    suspend fun capture(ownerId: Long, admitted: AtomicBoolean, onChunk: (ShortArray) -> Unit) {
        try {
            controller.open(
                config = LiveSessionConfig(sourceMode = SourceMode.MIC),
                onRms = { level ->
                    if (admitted.get()) owner.ifCurrent(ownerId) { repository.updateVisualizerLevel(level) }
                },
                startMicrophone = { start ->
                    if (!owner.isCurrent(ownerId)) false else {
                        start()
                        owner.isCurrent(ownerId)
                    }
                },
            ).collect { chunk -> if (admitted.get()) onChunk(chunk) }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            throw TranslationGummyMicrophoneUnavailable(error)
        }
    }
}
