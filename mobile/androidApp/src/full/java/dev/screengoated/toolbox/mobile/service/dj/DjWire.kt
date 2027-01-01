package dev.screengoated.toolbox.mobile.service.dj

import java.io.DataInputStream
import java.io.IOException
import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** What the music engine says. */
internal sealed interface DjEvent {
    /** It can play. Making one block takes it this long. */
    data class Ready(val blockMs: Float) : DjEvent

    /** The number of the take, then the samples of one block: just as the page reads it. */
    class Music(val message: ByteArray) : DjEvent

    data class Failed(val message: String) : DjEvent
}

/** The host's side of `native/live_music_protocol`. */
internal object DjWire {
    private const val STEP_SAMPLES = 1_920
    private const val STEPS_PER_BLOCK = 4
    private const val CHANNELS = 2
    const val BLOCK_BYTES = STEP_SAMPLES * STEPS_PER_BLOCK * CHANNELS * Short.SIZE_BYTES
    const val BLOCK_MS = 160
    const val TAKE_BYTES = 4
    private const val MAX_COMMAND_BYTES = 256 * 1024
    private const val MAX_TEXT_BYTES = 64 * 1024
    private const val READY = 1
    private const val MUSIC = 2
    private const val FAILED = 3

    /** The page writes its commands in the engine's own words, and the engine checks them. */
    fun writeCommand(output: OutputStream, command: String) {
        val body = command.toByteArray()
        require(body.size <= MAX_COMMAND_BYTES) { "The command is too long" }
        val message = ByteBuffer.allocate(Int.SIZE_BYTES + body.size).order(ByteOrder.LITTLE_ENDIAN)
        output.write(message.putInt(body.size).put(body).array())
        output.flush()
    }

    fun readEvent(input: DataInputStream): DjEvent {
        val kind = input.readUnsignedByte()
        val take = ByteArray(TAKE_BYTES).also(input::readFully)
        val length = Integer.reverseBytes(input.readInt())
        return when (kind) {
            READY -> {
                checkLength(length == Float.SIZE_BYTES)
                DjEvent.Ready(Float.fromBits(Integer.reverseBytes(input.readInt())))
            }
            MUSIC -> {
                checkLength(length == BLOCK_BYTES)
                val message = take.copyOf(TAKE_BYTES + BLOCK_BYTES)
                input.readFully(message, TAKE_BYTES, BLOCK_BYTES)
                DjEvent.Music(message)
            }
            FAILED -> {
                checkLength(length in 0..MAX_TEXT_BYTES)
                DjEvent.Failed(ByteArray(length).also(input::readFully).decodeToString())
            }
            else -> throw IOException("Unknown event of the music engine")
        }
    }

    private fun checkLength(fits: Boolean) {
        if (!fits) throw IOException("An event of the music engine has the wrong length")
    }
}
