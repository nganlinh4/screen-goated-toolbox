package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.preset.DefaultPresets
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

/** Replays `parity-fixtures/preset-system/prompt-refresh.json` against saved overrides. */
class PresetPromptRefreshTest {
    private val cases = Json.parseToJsonElement(
        generateSequence(File(requireNotNull(System.getProperty("user.dir"))).absoluteFile) { it.parentFile }
            .map { File(it, "parity-fixtures/preset-system/prompt-refresh.json") }
            .first(File::isFile)
            .readText(),
    ).jsonObject.getValue("cases").jsonArray.map { it.jsonObject }

    @Test
    fun aSavedPromptFollowsTheCurrentOneUntilTheUserWritesTheirOwn() {
        // Overrides belong to built-ins only, so a preset of the user is never one of them.
        val builtIns = DefaultPresets.all.associateBy { it.id }
        for (case in cases) {
            val canonical = builtIns[case.getValue("preset_id").jsonPrimitive.content] ?: continue
            val prompt = case.getValue("saved").jsonPrimitive.content
            val edited = canonical.blocks.first().copy(prompt = prompt, model = "my-model")
            val extra = if (case["extra_step"]?.jsonPrimitive?.content == "true") listOf(edited) else emptyList()
            val saved = listOf(edited) + canonical.blocks.drop(1) + extra

            val applied = canonical.applyOverride(PresetOverride(blocks = saved)).blocks

            val follows = case.getValue("current").jsonPrimitive.content == "true"
            val expected = edited.copy(prompt = if (follows) canonical.blocks.first().prompt else prompt)
            assertEquals(case.getValue("name").jsonPrimitive.content, listOf(expected) + saved.drop(1), applied)
        }
    }
}
