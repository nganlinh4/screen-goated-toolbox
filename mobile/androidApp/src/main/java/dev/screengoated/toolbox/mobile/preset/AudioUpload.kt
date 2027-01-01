package dev.screengoated.toolbox.mobile.preset

/** A recording as it is sent to a provider. */
internal class AudioUpload(val bytes: ByteArray, val fileName: String, val mediaType: String) {
    companion object {
        /** The same sound in fewer bytes, or the WAV itself when it cannot be compressed. */
        fun fromWav(wavBytes: ByteArray): AudioUpload =
            compress(wavBytes)?.takeIf { it.size < wavBytes.size }
                ?.let { AudioUpload(it, "audio.flac", "audio/flac") }
                ?: AudioUpload(wavBytes, "audio.wav", "audio/wav")

        private fun compress(wavBytes: ByteArray): ByteArray? {
            val samples = runCatching { PresetAudioCodec.decodePcm16MonoWav(wavBytes) }.getOrNull()
            return samples?.takeIf(ShortArray::isNotEmpty)
                ?.let { FlacEncoder.encode(it, PresetAudioCodec.SAMPLE_RATE_HZ) }
        }
    }
}
