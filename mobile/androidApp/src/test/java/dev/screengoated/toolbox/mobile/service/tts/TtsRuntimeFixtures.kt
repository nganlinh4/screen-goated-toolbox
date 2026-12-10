package dev.screengoated.toolbox.mobile.service.tts

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject

/** A shared case file from parity-fixtures/tts-runtime/, which Windows replays too. */
internal fun ttsRuntimeFixture(name: String): JsonObject {
    val start = File(requireNotNull(System.getProperty("user.dir"))).absoluteFile
    val file = generateSequence(start) { it.parentFile }
        .map { File(it, "parity-fixtures/tts-runtime/$name") }
        .firstOrNull(File::isFile)
        ?: error("Missing tts-runtime fixture $name above $start")
    return Json.parseToJsonElement(file.readText()).jsonObject
}
