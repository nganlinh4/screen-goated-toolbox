package dev.screengoated.toolbox.mobile.service.dj

import dev.screengoated.toolbox.mobile.service.ForegroundNotificationIds
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.EOFException
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class DjWireTest {
    private fun event(kind: Int, take: Int, body: ByteArray): ByteArray =
        ByteBuffer.allocate(9 + body.size).order(ByteOrder.LITTLE_ENDIAN).put(kind.toByte()).putInt(take).putInt(body.size).put(body).array()

    private fun read(vararg events: ByteArray) =
        DataInputStream(ByteArrayInputStream(events.fold(ByteArray(0), ByteArray::plus)))

    @Test
    fun commandsCarryTheirLengthInBytes() {
        val output = ByteArrayOutputStream()
        DjWire.writeCommand(output, "{\"do\":\"stop\",\"x\":\"é\"}")
        val written = ByteBuffer.wrap(output.toByteArray()).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(22, written.int)
        assertEquals("{\"do\":\"stop\",\"x\":\"é\"}", output.toByteArray().drop(4).toByteArray().decodeToString())
    }

    @Test
    fun eventsComeBackInOrder() {
        val sound = ByteArray(DjWire.BLOCK_BYTES) { (it * 7).toByte() }
        val ready = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putFloat(92.5f).array()
        val input = read(event(1, 0, ready), event(2, 513, sound), event(3, 0, "out of memory".toByteArray()))
        assertEquals(DjEvent.Ready(92.5f), DjWire.readEvent(input))
        val music = DjWire.readEvent(input) as DjEvent.Music
        // The page reads the take and the samples from one message.
        assertEquals(513, ByteBuffer.wrap(music.message).order(ByteOrder.LITTLE_ENDIAN).int)
        assertArrayEquals(sound, music.message.copyOfRange(DjWire.TAKE_BYTES, music.message.size))
        assertEquals(DjEvent.Failed("out of memory"), DjWire.readEvent(input))
        assertThrows(EOFException::class.java) { DjWire.readEvent(input) }
    }

    @Test
    fun brokenEventsAreRefused() {
        for (bad in listOf(event(9, 0, ByteArray(0)), event(2, 1, ByteArray(8)), event(1, 0, ByteArray(3)), event(3, 0, ByteArray(70_000)))) {
            assertThrows(IOException::class.java) { DjWire.readEvent(read(bad)) }
        }
    }

    @Test
    fun fileNamesFitIntoDownloads() {
        assertEquals("Lo-fi, rain on tin.wav", djFileName("Lo-fi, rain on tin.wav"))
        assertEquals("a b c.png", djFileName("a/b\\c.png"))
        assertEquals("DJ.wav", djFileName("../.wav"))
        assertEquals(124, djFileName("x".repeat(400) + ".wav").length)
    }

    @Test
    fun onlyProcessorsWithMatrixCodeOnEveryCoreAreAble() {
        val able = "processor\t: 0\nFeatures\t: fp asimd asimddp i8mm\nprocessor\t: 1\nFeatures\t: fp asimd asimddp i8mm\n"
        assertEquals(true, hasMatrixCode(able))
        assertEquals(false, hasMatrixCode(able + "Features\t: fp asimd asimddp\n"))
        assertEquals(false, hasMatrixCode(""))
    }

    @Test
    fun theDjHasItsOwnNotification() {
        assertEquals(ForegroundNotificationIds.DJ_PLAYBACK, DjPlaybackService.NOTIFICATION_ID)
    }
}
