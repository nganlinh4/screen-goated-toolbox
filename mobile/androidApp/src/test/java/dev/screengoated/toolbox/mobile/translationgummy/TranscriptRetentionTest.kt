package dev.screengoated.toolbox.mobile.translationgummy

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Test

class TranscriptRetentionTest {
    @Test
    fun retentionAndDeletionPreserveTheSamePairsAsWindows() {
        val path = "parity-fixtures/translation-gummy/transcript-persistence.json"
        val root = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).absoluteFile) {
            it.parentFile
        }.first { File(it, path).isFile }
        val rule = Json.parseToJsonElement(File(root, path).readText()).jsonObject.getValue("retention").jsonObject
        fun number(key: String) = rule.getValue(key).jsonPrimitive.int
        assertEquals(number("default"), transcriptLimit(null, 0))
        assertEquals(number("upgradeLimit"), transcriptLimit(null, number("upgradeRows")))
        assertEquals(number("minimum"), transcriptLimit(0, 0))
        assertEquals(number("maximum"), transcriptLimit(1000, 0))
        for (test in rule.getValue("cases").jsonArray) {
            val case = test.jsonObject
            val rows = case.getValue("roles").jsonArray.mapIndexed { index, value ->
                TranslationGummyTranscriptItem(
                    id = index.toLong() + 1,
                    role = TranslationGummyTranscriptRole.valueOf(value.jsonPrimitive.content.uppercase()),
                    text = "", isFinal = true, updatedAtMs = 0,
                )
            }
            val kept = case["delete"]?.let { rows.withoutGroup(it.jsonPrimitive.long) }
                ?: rows.retainedRows(case.getValue("limit").jsonPrimitive.int)
            assertEquals(case.getValue("keep").jsonArray.map { it.jsonPrimitive.long }, kept.map { it.id })
        }
    }
}
