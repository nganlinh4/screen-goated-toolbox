package dev.screengoated.toolbox.mobile.preset

import java.io.File
import java.time.Duration
import java.time.Instant
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelFeedFreshnessTest {
    @After
    fun clearFeed() {
        PresetModelFeed.publish(null)
    }

    @Test
    fun feedFreshnessMatchesTheSharedPlatformFixture() {
        val fixture = JSONObject(fixtureFile().readText())
        assertEquals(MAX_FEED_AGE, Duration.ofHours(fixture.getLong("maxAgeHours")))
        val times = fixture.getJSONArray("publicationTimes")
        for (index in 0 until times.length()) {
            val case = times.getJSONObject(index)
            val expected = if (case.isNull("instant")) null else Instant.parse(case.getString("instant"))
            assertEquals(case.getString("text"), expected, parseRfc3339(case.getString("text")))
        }
        val current = fixture.getJSONArray("current")
        for (index in 0 until current.length()) {
            val case = current.getJSONObject(index)
            assertEquals(
                case.getString("name"),
                case.getBoolean("current"),
                feed(case.getString("generatedAt")).isCurrentAt(Instant.parse(case.getString("now"))),
            )
        }
        val refresh = fixture.getJSONArray("refresh")
        for (index in 0 until refresh.length()) {
            val case = refresh.getJSONObject(index)
            val cached = if (case.isNull("cached")) null else feed(case.getString("cached"))
            val accepted = runCatching {
                acceptFeedRefresh(feed(case.getString("candidate")), cached, Instant.parse(case.getString("now")))
            }.isSuccess
            assertEquals(case.getString("name"), case.getBoolean("accepted"), accepted)
        }
    }

    @Test
    fun anAgedOutFeedIsWithheldOnEveryReadAndRetractedForObservers() {
        val published = feed("2026-10-18T00:00:00Z")
        PresetModelFeed.publish(published)
        assertSame(published, PresetModelFeed.current(Instant.parse("2026-10-18T23:00:00Z")))
        assertNull(PresetModelFeed.current(Instant.parse("2026-10-19T00:00:01Z")))

        val revision = PresetModelFeed.state.value.revision
        PresetModelFeed.withholdExpired(Instant.parse("2026-10-18T23:00:00Z"))
        assertEquals(revision, PresetModelFeed.state.value.revision)
        PresetModelFeed.withholdExpired(Instant.parse("2026-10-19T00:00:01Z"))
        assertNull(PresetModelFeed.state.value.feed)
        assertTrue(PresetModelFeed.state.value.revision > revision)
    }

    @Test
    fun anUnparseablePublicationTimeRejectsTheWholeFeed() {
        assertTrue(runCatching { validateAvailabilityFeed(feed("x")) }.isFailure)
        validateAvailabilityFeed(feed("2026-10-18T00:00:00Z"))
    }

    private fun feed(generatedAt: String) = AvailabilityFeed(
        schemaVersion = 3,
        controlVersion = 1,
        availabilityGateVersion = 1,
        provider = "nvidia",
        generatedAt = generatedAt,
        models = emptyList(),
    )

    private fun fixtureFile(): File =
        generateSequence(File(requireNotNull(System.getProperty("user.dir"))).absoluteFile) { it.parentFile }
            .map { File(it, "parity-fixtures/model-catalog/feed-freshness.json") }
            .first(File::isFile)
}
