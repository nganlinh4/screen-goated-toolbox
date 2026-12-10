package dev.screengoated.toolbox.mobile.preset

import java.time.Duration
import java.time.Instant
import java.time.LocalDate

/**
 * How long after publication a signed feed may still steer routing. The publisher
 * runs every two hours, so an older feed means publication has stopped; the app
 * then behaves exactly as when no feed exists. Mirrors Windows `MAX_FEED_AGE_HOURS`.
 */
internal val MAX_FEED_AGE: Duration = Duration.ofHours(24)

private val RFC_3339 = Regex(
    """(\d{4})-(\d{2})-(\d{2})[Tt ](\d{2}):(\d{2}):(\d{2})(?:\.(\d+))?(?:([Zz])|([+\-\u2212])(\d{2}):(\d{2}))""",
)

/**
 * Parses an RFC 3339 date-time with the grammar Windows accepts (chrono's
 * `parse_from_rfc3339`): `T`, `t` or a space between date and time, optional
 * fractional seconds, and `Z` or a numeric `HH:MM` offset below 24 hours (the
 * Unicode minus sign included).
 */
internal fun parseRfc3339(text: String): Instant? {
    val match = RFC_3339.matchEntire(text) ?: return null
    val part = match.groupValues
    val date = runCatching { LocalDate.of(part[1].toInt(), part[2].toInt(), part[3].toInt()) }.getOrNull()
        ?: return null
    val hour = part[4].toInt()
    val minute = part[5].toInt()
    val second = part[6].toInt()
    // Second 60 is an RFC 3339 leap second; it counts as the next instant.
    if (hour > 23 || minute > 59 || second > 60) return null
    val offsetSeconds = if (part[8].isNotEmpty()) 0 else {
        val offsetHour = part[10].toInt()
        val offsetMinute = part[11].toInt()
        if (offsetHour > 23 || offsetMinute > 59) return null
        (offsetHour * 3_600 + offsetMinute * 60) * if (part[9] == "+") 1 else -1
    }
    val nanos = part[7].take(9).padEnd(9, '0').toInt()
    val epochSecond = date.toEpochDay() * 86_400L + hour * 3_600L + minute * 60L + second - offsetSeconds
    return Instant.ofEpochSecond(epochSecond, nanos.toLong())
}

/** The publication instant, when `generatedAt` is a valid RFC 3339 time. */
internal fun AvailabilityFeed.publishedAt(): Instant? = parseRfc3339(generatedAt)

/** Whether the feed was published recently enough to act on at [now]. */
internal fun AvailabilityFeed.isCurrentAt(now: Instant): Boolean =
    publishedAt()?.let { published -> Duration.between(published, now) <= MAX_FEED_AGE } ?: false

/**
 * Refuses a verified download that would not make routing more current. A
 * publication past its freshness limit means the publisher has stopped, and one
 * older than the cached feed is a replay; neither may replace the cache.
 */
internal fun acceptFeedRefresh(candidate: AvailabilityFeed, cached: AvailabilityFeed?, now: Instant) {
    require(candidate.isCurrentAt(now)) {
        "Availability feed generated ${candidate.generatedAt} is past its freshness limit"
    }
    val cachedAt = cached?.publishedAt() ?: return
    val candidateAt = candidate.publishedAt()
    require(candidateAt != null && !cachedAt.isAfter(candidateAt)) {
        "Availability feed generated ${candidate.generatedAt} is older than the cached feed generated ${cached.generatedAt}"
    }
}
