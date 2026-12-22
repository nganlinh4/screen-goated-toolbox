package dev.screengoated.toolbox.mobile.service.preset

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PresetAudioRecordingWindowTest {
    private val cssSize = generateSequence(File("").absoluteFile) { it.parentFile }
        .map { it.resolve("parity-fixtures/preset-system/audio-runtime.json") }
        .first { it.exists() }
        .let { Json.parseToJsonElement(it.readText()).jsonObject }
        .getValue("recording_shell_contract").jsonObject
        .getValue("css_size").jsonObject

    @Test
    fun `the recording window has the Windows size whatever the shape of the screen`() {
        val width = cssSize.getValue("width").jsonPrimitive.int
        val height = cssSize.getValue("height").jsonPrimitive.int
        // Small phone, tall phone, the same phone sideways, foldable, tablet.
        val screens = listOf(640 to 2f, 1080 to 2.625f, 2400 to 2.625f, 1812 to 2.625f, 2560 to 2f)
        screens.forEach { (screenWidth, density) ->
            val (actualWidth, actualHeight) = audioRecordingWindowDimensions(screenWidth, density)
            assertEquals("$screenWidth px at $density", width * density, actualWidth.toFloat(), 1f)
            assertEquals("$screenWidth px at $density", height * density, actualHeight.toFloat(), 1f)
        }
    }

    @Test
    fun `a screen too small for the window still shows all of it`() {
        val (width, _) = audioRecordingWindowDimensions(screenWidth = 480, density = 2f)
        assertTrue("$width", width < 480)
    }
}
