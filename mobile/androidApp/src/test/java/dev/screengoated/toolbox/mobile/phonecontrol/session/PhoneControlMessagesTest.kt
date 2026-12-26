package dev.screengoated.toolbox.mobile.phonecontrol.session

import dev.screengoated.toolbox.mobile.phonecontrol.GeneratedPhoneControlContract
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths

class PhoneControlMessagesTest {
    @Test
    fun `dual core live setup delegates device work to action core with no screen images or confirmation prompts`() {
        val declarations = JsonArray(
            GeneratedPhoneControlContract.LIVE_TOOLS.sorted().map { name ->
                buildJsonObject {
                    put("name", name)
                    put("parameters", JsonObject(emptyMap()))
                }
            },
        )
        val payload = buildPhoneControlSetupPayload(
            assets = PhoneControlContractAssets(
                functionDeclarations = declarations,
                canonicalPrompt = "Control ${GeneratedPhoneControlContract.PLATFORM_DEVICE_TOKEN}.",
            ),
            capabilityContext = "",
            voiceName = "Aoede",
        )

        val setup = Json.parseToJsonElement(payload)
            .jsonObject
            .getValue("setup")
            .jsonObject
        val instruction = setup
            .getValue("systemInstruction")
            .jsonObject
            .getValue("parts")
            .jsonArray[0]
            .jsonObject
            .getValue("text")
            .jsonPrimitive
            .content
        val liveDeclarations = setup
            .getValue("tools")
            .jsonArray[0]
            .jsonObject
            .getValue("functionDeclarations")
            .jsonArray

        assertEquals(5, liveDeclarations.size)
        assertTrue(liveDeclarations.all { it.jsonObject["behavior"]?.jsonPrimitive?.content == "BLOCKING" })
        assertEquals(
            GeneratedPhoneControlContract.LIVE_TOOLS,
            liveDeclarations.map { it.jsonObject.getValue("name").jsonPrimitive.content }.toSet(),
        )
        assertTrue(instruction.contains("audio-only"))
        assertTrue(instruction.contains("Action Core"))
        assertTrue(instruction.contains("without confirmation prompts"))
        assertNull(setup.getValue("generationConfig").jsonObject["mediaResolution"])
        assertFalse(instruction.contains("surface token returned by list_windows"))
        assertFalse(instruction.contains("ask one concise clarification"))
    }

    @Test
    fun `canonical contract documents dual core audio only live session without confirmation prompts`() {
        val prompt = Files.readAllBytes(canonicalPromptPath()).decodeToString()

        assertTrue(prompt.contains("{{PLATFORM_DEVICE}}"))
        assertFalse(prompt.contains("protect your privacy", ignoreCase = true))
        assertFalse(prompt.contains("confirm:true", ignoreCase = true))
    }

    @Test
    fun `live endpoint thinking compression and vad match shared control fixture`() {
        val setup = Json.parseToJsonElement(
            buildPhoneControlSetupPayload(
                assets = PhoneControlContractAssets(
                    functionDeclarations = JsonArray(emptyList()),
                    canonicalPrompt = "Control ${GeneratedPhoneControlContract.PLATFORM_DEVICE_TOKEN}.",
                ),
                capabilityContext = "",
                voiceName = "Aoede",
            ),
        ).jsonObject.getValue("setup").jsonObject
        val fixture = Json.parseToJsonElement(
            Files.readAllBytes(fixturePath()).decodeToString(),
        ).jsonObject.getValue("live_session").jsonObject
        assertEquals(
            "models/${fixture.getValue("api_model").jsonPrimitive.content}",
            setup.getValue("model").jsonPrimitive.content,
        )
        assertEquals(
            fixture.getValue("thinking_config"),
            setup.getValue("generationConfig").jsonObject["thinkingConfig"] ?: JsonNull,
        )
        assertEquals(
            fixture.getValue("realtime_input_config"),
            setup.getValue("realtimeInputConfig"),
        )
        val fixtureCompression = fixture.getValue("context_window_compression").jsonObject
        val wireCompression = setup.getValue("contextWindowCompression").jsonObject
        assertEquals(
            fixtureCompression.getValue("triggerTokens"),
            wireCompression.getValue("triggerTokens"),
        )
        assertEquals(
            fixtureCompression.getValue("targetTokens"),
            wireCompression.getValue("slidingWindow").jsonObject.getValue("targetTokens"),
        )
        assertTrue(fixture.getValue("audio_only_no_screen_images").jsonPrimitive.content.toBoolean())
    }

    @Test
    fun `live speech remains multilingual without an app locale override`() {
        val setup = Json.parseToJsonElement(
            buildPhoneControlSetupPayload(
                assets = PhoneControlContractAssets(
                    functionDeclarations = JsonArray(emptyList()),
                    canonicalPrompt = "Control ${GeneratedPhoneControlContract.PLATFORM_DEVICE_TOKEN}.",
                ),
                capabilityContext = "",
                voiceName = "Aoede",
            ),
        ).jsonObject.getValue("setup").jsonObject

        assertTrue(setup.containsKey("inputAudioTranscription"))
        assertTrue(setup.containsKey("outputAudioTranscription"))
        assertFalse(setup.hasKeyRecursively("languageCode"))
    }

    private fun JsonElement.hasKeyRecursively(key: String): Boolean = when (this) {
        is JsonObject -> containsKey(key) || values.any { it.hasKeyRecursively(key) }
        is JsonArray -> any { it.hasKeyRecursively(key) }
        else -> false
    }

    private fun fixturePath(): Path {
        val candidates = listOf(
            Paths.get("..", "parity-fixtures", "phone-control", "model-chain.json"),
            Paths.get("..", "..", "parity-fixtures", "phone-control", "model-chain.json"),
            Paths.get("parity-fixtures", "phone-control", "model-chain.json"),
        )
        return candidates.firstOrNull(Files::exists)
            ?: error("Missing Phone Control model-chain fixture. Tried: $candidates")
    }

    private fun canonicalPromptPath(): Path {
        val candidates = listOf(
            Paths.get("..", "..", "parity-fixtures", "phone-control", "prompt-core.txt"),
            Paths.get("..", "parity-fixtures", "phone-control", "prompt-core.txt"),
            Paths.get("parity-fixtures", "phone-control", "prompt-core.txt"),
        )
        return candidates.firstOrNull(Files::exists)
            ?: error("Missing canonical Phone Control prompt. Tried: $candidates")
    }
}
