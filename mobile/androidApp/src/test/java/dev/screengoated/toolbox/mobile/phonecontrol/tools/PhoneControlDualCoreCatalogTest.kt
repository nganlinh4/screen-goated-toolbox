package dev.screengoated.toolbox.mobile.phonecontrol.tools

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneControlDualCoreCatalogTest {
    @Test
    fun generatedDualCoreCatalogHasFiveBlockingLiveToolsAndTenActionCoreTools() {
        val root = Json.parseToJsonElement(findGeneratedCatalog().readText()).jsonObject
        assertEquals(2, root.getValue("schemaVersion").jsonPrimitive.content.toInt())
        val liveDecls = root.getValue("functionDeclarations").jsonArray
        val coreDecls = root.getValue("actionCoreTools").jsonArray
        val liveNames = liveDecls.map { it.jsonObject.getValue("name").jsonPrimitive.content }
        val coreNames = coreDecls.map { it.jsonObject.getValue("name").jsonPrimitive.content }

        assertEquals(5, liveNames.size)
        assertEquals(liveNames.size, liveNames.toSet().size)
        assertTrue(liveDecls.all { it.jsonObject["behavior"]?.jsonPrimitive?.content == "BLOCKING" })
        assertEquals(
            setOf("act", "keep_scrolling", "watch", "recall_history", "end_session"),
            liveNames.toSet(),
        )
        assertEquals(10, coreNames.size)
        assertEquals(coreNames.size, coreNames.toSet().size)
        assertEquals(
            setOf("run_program", "do", "batch", "open_url", "read", "look", "system", "playback", "show", "search"),
            coreNames.toSet(),
        )
    }

    private fun findGeneratedCatalog(): File {
        val workingDirectory = requireNotNull(System.getProperty("user.dir"))
        var directory: File? = File(workingDirectory).absoluteFile
        while (directory != null) {
            val candidate = File(directory, GENERATED_CATALOG_PATH)
            if (candidate.isFile) return candidate
            directory = directory.parentFile
        }
        error("Missing generated Phone Control catalog at $GENERATED_CATALOG_PATH")
    }

    private companion object {
        const val GENERATED_CATALOG_PATH =
            "androidApp/build/generated/phoneControlContract/assets/phone_control/catalog.json"
    }
}
