package dev.screengoated.toolbox.mobile.shared.failure

import java.io.File
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UserFailureClassificationTest {
    @Test
    fun sharedClassificationFixtureMatchesWindows() {
        val cases = JSONObject(fixtureFile().readText()).getJSONArray("cases")
        assertTrue(cases.length() > 0)
        for (index in 0 until cases.length()) {
            val case = cases.getJSONObject(index)
            val name = case.getString("name")
            val failure = UserFailure.fromText(case.getString("raw"))
            assertEquals(name, case.getString("kind"), failure.kind.code)
            assertEquals(name, case.optString("provider").takeUnless { case.isNull("provider") }, failure.provider)
            assertEquals(name, case.getBoolean("transient"), failure.kind.isTransient)
        }
    }

    @Test
    fun droppedConnectionsAreALostConnectionWithTheirOwnWords() {
        val lost = listOf(
            UserFailure.fromText("Gemini closed (code 1006): the connection closed without a reason"),
            UserFailure.fromThrowable(java.io.EOFException()),
            UserFailure.fromThrowable(java.net.SocketException("Connection reset")),
            dev.screengoated.toolbox.mobile.shared.live.liveUserFailure(
                dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed.of(1000, ""),
            ),
        )
        for (failure in lost) {
            assertEquals(failure.detail, FailureKind.OFFLINE, failure.kind)
            assertTrue(failure.detail, failure.connectionLost)
        }
        assertEquals(
            "Lost connection to Gemini" to "The connection dropped. Check your internet connection and try again.",
            lost.last().text("en"),
        )
        val unreachable = UserFailure.fromThrowable(java.net.UnknownHostException("generativelanguage.googleapis.com"))
        assertEquals(FailureKind.OFFLINE, unreachable.kind)
        assertFalse(unreachable.connectionLost)
        for (language in listOf("en", "ko", "vi")) {
            assertTrue(language, lost.last().text(language).first != unreachable.at("google").text(language).first)
        }
        // A refusal close keeps its final meaning: retrying cannot clear it.
        val refused = UserFailure.fromText("Gemini closed (code 1008): the connection closed without a reason")
        assertEquals(FailureKind.OTHER, refused.kind)
    }

    @Test
    fun deviceHintsNameAndroidSettingsInsteadOfWindows() {
        // Documented deviation: Windows hints point at Windows settings.
        for (language in listOf("en", "ko", "vi")) {
            for (kind in listOf(FailureKind.MICROPHONE_UNAVAILABLE, FailureKind.AUDIO_OUTPUT_UNAVAILABLE)) {
                val hint = UserFailure(kind).text(language).second
                assertTrue("$language $kind: $hint", "Android" in hint)
                assertFalse("$language $kind: $hint", "Windows" in hint)
            }
        }
    }

    @Test
    fun credentialTitlesStayTheSharedApiKeyText() {
        assertEquals("You haven't entered a Gemini API key!", UserFailure.fromText("NO_API_KEY:gemini").text("en").first)
        assertEquals("Invalid API key!", UserFailure.fromText("API key not valid").text("en").first)
        assertEquals(
            "You haven't entered a Gemini API key! Add your Gemini API key in Settings.",
            UserFailure.fromText("NO_API_KEY:gemini").sentence("en"),
        )
        assertEquals("You haven't entered a Gemini API key!", UserFailure.fromText("NO_API_KEY:gemini").message("en"))
    }

    @Test
    fun wordingMatchesWindowsForLiveCauses() {
        val quota = UserFailure.fromText(
            "Gemini closed (code 1011): You exceeded your current quota, please check your plan and billing details.",
        )
        assertEquals(
            "Gemini quota reached" to
                "Your plan's request limit is used up. Wait a minute, or check your plan and billing with Gemini.",
            quota.text("en"),
        )
        val other = UserFailure.fromText("Synthesizer returned an unknown voice id")
        assertEquals(
            "Text-to-speech failed" to "Synthesizer returned an unknown voice id",
            other.text("en", "Text-to-speech"),
        )
        val unusable = UserFailure.fromText("PROVIDER_RESPONSE_INVALID:Provider stream ended before completion")
            .at("groq", "Llama")
        assertEquals("Llama sent an unusable answer. Try again, or choose another model.", unusable.sentence("en"))
        for (language in listOf("en", "ko", "vi")) {
            val (title, hint) = UserFailure.fromText("Gemini API HTTP 503").text(language)
            assertTrue(language, title.contains("Gemini") && hint.isNotEmpty())
            assertFalse(language, title.contains("{") || hint.contains("{"))
        }
    }

    @Test
    fun theKnownProviderAndModelWinOverTextScraping() {
        val failure = UserFailure.fromText("OpenRouter API Error HTTP 429: google/gemini-flash is rate limited")
            .at("openrouter", "Gemini via OpenRouter")
        assertEquals("openrouter", failure.provider)
        assertEquals("Gemini via OpenRouter", failure.model)
        assertEquals("google", UserFailure.fromText("x").at("gemini").provider)
    }

    @Test
    fun causeChainsAreReadInFullAndLongCausesAreOneBoundedLine() {
        val wrapped = IllegalStateException("reconnect", RuntimeException("API key not valid. Please pass a valid API key."))
        assertEquals(FailureKind.INVALID_KEY, UserFailure.fromThrowable(wrapped).kind)
        val line = oneLine("first line\nsecond ${"x".repeat(400)}")
        assertFalse(line.contains('\n'))
        assertEquals(UserFailure.DETAIL_LIMIT, line.length)
    }

    private fun fixtureFile(): File {
        var directory: File? = File(requireNotNull(System.getProperty("user.dir"))).canonicalFile
        while (directory != null) {
            val candidate = File(directory, "parity-fixtures/user-failures/classification.json")
            if (candidate.isFile) return candidate
            directory = directory.parentFile
        }
        error("Could not locate the user-failures classification fixture.")
    }
}
