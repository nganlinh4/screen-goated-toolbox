package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.live.TranscriptionDelivery
import java.io.File
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class TranscriptionDeliveryTest {
    /** Frames captured from gemini-3.5-transcribe-live in SMART mode. */
    @Test fun sharedDocumentContract() {
        val file = sequenceOf(
            File("../parity-fixtures/gemini-transcribe-stream/document.json"),
            File("../../parity-fixtures/gemini-transcribe-stream/document.json"),
        ).first { it.isFile }
        val root = Json.parseToJsonElement(file.readText()).jsonObject
        for (case in root.getValue("cases").jsonArray) {
            val state = TranscriptionDelivery()
            val name = case.jsonObject.getValue("name").jsonPrimitive.content
            for (event in case.jsonObject.getValue("events").jsonArray) {
                val value = event.jsonObject
                val session = when {
                    value["restart"]?.jsonPrimitive?.boolean == true -> state.startProviderSession()
                    value["stop"]?.jsonPrimitive?.boolean == true -> state.finishPending()
                    else -> {
                        val final = value["final"]?.jsonPrimitive?.content
                        state.update(final ?: value.getValue("interim").jsonPrimitive.content, final != null)
                        state.sessionText()
                    }
                }
                assertEquals(name, value.getValue("session").jsonPrimitive.content, session)
                assertEquals(name, value.getValue("display").jsonPrimitive.content, state.display())
            }
        }
    }

    @Test fun stopKeepsAnUnfinishedPhraseOnce() {
        val state = TranscriptionDelivery()
        state.update("still speaking", false)
        assertEquals("still speaking", state.finishPending())
        assertEquals("still speaking", state.committed)
        assertEquals("", state.finishPending())
        assertFalse(state.update("late final", true))
    }
}
