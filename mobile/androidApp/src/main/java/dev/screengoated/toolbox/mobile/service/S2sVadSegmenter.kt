package dev.screengoated.toolbox.mobile.service

/** Noise floor a fresh gate assumes before it has heard any frame. */
internal const val INITIAL_NOISE_FLOOR = 0.004f

internal fun speechThresholdForNoise(noiseFloor: Float): Float =
    (noiseFloor * SPEECH_THRESHOLD_MULTIPLIER).coerceIn(MIN_SPEECH_THRESHOLD, MAX_SPEECH_THRESHOLD)

/** Port of Windows `update_noise_floor` (src/api/realtime_audio/s2s/utils.rs). */
internal fun updateNoiseFloor(
    noiseFloor: Float,
    rms: Float,
    speechThreshold: Float,
    isSpeech: Boolean,
): Float {
    if (isSpeech) return noiseFloor
    val learnLimit = minOf(NOISE_LEARN_MAX_RMS, speechThreshold * NOISE_LEARN_THRESHOLD_RATIO)
    if (rms <= learnLimit) return noiseFloor * 0.98f + rms * 0.02f
    return minOf(noiseFloor, MAX_SPEECH_THRESHOLD / SPEECH_THRESHOLD_MULTIPLIER) * 0.995f
}

/** A segment cut from the frame stream, before the send gate. */
internal class S2sVadCut(
    val samples: ShortArray,
    /** Index of the segment's first sample in the stream pushed so far. */
    val startSample: Long,
    val speechFrames: Int,
    val peakRms: Float,
)

internal sealed interface S2sVadStep {
    /** The frame joined the preroll or the open segment. */
    data object Buffered : S2sVadStep

    /** The frame opened a segment. */
    data object SpeechStarted : S2sVadStep

    /** The frame closed a segment. */
    class Cut(val cut: S2sVadCut) : S2sVadStep
}

/**
 * Port of the Windows `VadSegmenter` (src/api/realtime_audio/s2s/vad.rs).
 * A segment opens on a speech frame with up to [PREROLL_SAMPLES] of audio
 * ending with that frame, and closes after [END_SILENCE_FRAMES] of silence
 * once it holds [TARGET_SEGMENT_SAMPLES], or at [MAX_SEGMENT_SAMPLES].
 * Both platforms replay parity-fixtures/gemini-s2s-vad/segmentation.json.
 */
internal class S2sVadSegmenter {
    var noiseFloor: Float = INITIAL_NOISE_FLOOR
        private set
    val speechThreshold: Float get() = speechThresholdForNoise(noiseFloor)

    /** The most recent samples while no segment is open, current frame included. */
    private val preroll = ShortArray(PREROLL_SAMPLES)
    private var prerollSize = 0
    private var active = ShortSampleBuffer(TARGET_SEGMENT_SAMPLES + PREROLL_SAMPLES)
    private var activeStartSample = 0L
    private var activeSpeechFrames = 0
    private var activePeakRms = 0f
    private var silenceFrames = 0
    private var pushedSamples = 0L

    val activeSampleCount: Int get() = active.size

    /** RMS of the last pushed frame, for capture diagnostics. */
    var lastFrameRms: Float = 0f
        private set

    /** Whether the last pushed frame classified as speech. */
    var lastFrameIsSpeech: Boolean = false
        private set

    fun pushFrame(frame: ShortArray): S2sVadStep {
        val frameRms = rms(frame)
        val threshold = speechThreshold
        val isSpeech = frameRms >= threshold || frameRms >= ABSOLUTE_SPEECH_RMS
        noiseFloor = updateNoiseFloor(noiseFloor, frameRms, threshold, isSpeech)
        lastFrameRms = frameRms
        lastFrameIsSpeech = isSpeech
        pushedSamples += frame.size

        if (active.size == 0) {
            // The preroll already ends with this frame, so a speech frame
            // enters its segment exactly once, as the preroll's tail.
            appendPreroll(frame)
            if (!isSpeech) return S2sVadStep.Buffered
            activeStartSample = pushedSamples - prerollSize
            active.addAll(preroll.copyOf(prerollSize))
            prerollSize = 0
            activeSpeechFrames = 1
            activePeakRms = frameRms
            silenceFrames = 0
            return S2sVadStep.SpeechStarted
        }

        active.addAll(frame)
        activePeakRms = maxOf(activePeakRms, frameRms)
        if (isSpeech) {
            activeSpeechFrames += 1
            silenceFrames = 0
        } else {
            silenceFrames += 1
        }

        val longEnough = active.size >= MIN_SEGMENT_SAMPLES
        val targetHit = active.size >= TARGET_SEGMENT_SAMPLES
        val maxHit = active.size >= MAX_SEGMENT_SAMPLES
        val silenceHit = targetHit && silenceFrames >= END_SILENCE_FRAMES
        return if (longEnough && (silenceHit || maxHit)) {
            S2sVadStep.Cut(takeCut())
        } else {
            S2sVadStep.Buffered
        }
    }

    /**
     * Ends the stream: [tail] is the final partial frame. The open segment is
     * returned when it is long enough to send.
     */
    fun finish(tail: ShortArray = ShortArray(0)): S2sVadCut? {
        if (tail.isNotEmpty()) {
            if (active.size == 0) activeStartSample = pushedSamples
            active.addAll(tail)
        }
        return if (active.size >= MIN_SEGMENT_SAMPLES) takeCut() else null
    }

    /** Keeps the newest [PREROLL_SAMPLES] of the preroll followed by [frame]. */
    private fun appendPreroll(frame: ShortArray) {
        val fromFrame = minOf(frame.size, PREROLL_SAMPLES)
        val kept = minOf(prerollSize, PREROLL_SAMPLES - fromFrame)
        preroll.copyInto(preroll, 0, prerollSize - kept, prerollSize)
        frame.copyInto(preroll, kept, frame.size - fromFrame, frame.size)
        prerollSize = kept + fromFrame
    }

    private fun takeCut(): S2sVadCut {
        val cut = S2sVadCut(
            samples = active.toShortArray(),
            startSample = activeStartSample,
            speechFrames = activeSpeechFrames,
            peakRms = activePeakRms,
        )
        active = ShortSampleBuffer(TARGET_SEGMENT_SAMPLES + PREROLL_SAMPLES)
        activeSpeechFrames = 0
        activePeakRms = 0f
        silenceFrames = 0
        return cut
    }
}
