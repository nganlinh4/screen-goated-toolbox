package dev.screengoated.toolbox.mobile.shared.live

/**
 * Reconnect pacing for continuous Gemini Live transcription.
 *
 * A session that opens and then fails before it proves healthy belongs to the
 * same failure streak as an open that fails outright, so the backoff and the
 * attempt limit span the whole streak instead of restarting at every
 * successful open. The streak ends only when a session delivers results or
 * stays connected for [healthySessionMs]. Times are monotonic milliseconds.
 *
 * Port of Windows `ReconnectBudget` (src/api/audio/live_reconnect.rs); both
 * replay `reconnectBudget` in
 * parity-fixtures/gemini-live-session/transcription-send-recovery.json.
 */
class GeminiLiveReconnectBudget(
    connectedAtMs: Long,
    private val maxOpens: Int = LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS,
    private val healthySessionMs: Long = HEALTHY_SESSION_MS,
    private val backoff: GeminiLiveBackoffPolicy = GeminiLiveBackoffPolicy(),
) {
    /** Opens made since the last session that proved healthy. */
    private var opensInStreak = 0

    /** When the current session opened; null while reconnecting. */
    private var connectedAtMs: Long? = connectedAtMs

    init {
        requireMonotonic(connectedAtMs)
        require(maxOpens >= 0) { "maxOpens must be non-negative" }
        require(healthySessionMs >= 0) { "healthySessionMs must be non-negative" }
    }

    /** The current session delivered results, so the failure streak is over. */
    fun sessionDelivered() {
        opensInStreak = 0
    }

    /**
     * The wait before the next open, or null once the streak has spent every
     * attempt. The first open of a streak is immediate; later ones follow the
     * shared backoff schedule.
     */
    fun nextOpen(nowMs: Long): Long? {
        requireMonotonic(nowMs)
        val connectedAt = connectedAtMs
        connectedAtMs = null
        if (connectedAt != null && nowMs - connectedAt >= healthySessionMs) {
            opensInStreak = 0
        }
        if (opensInStreak >= maxOpens) return null
        val waitMs = if (opensInStreak == 0) 0L else backoff.delayMs(opensInStreak - 1)
        opensInStreak += 1
        return waitMs
    }

    /** A replacement session opened at [nowMs]. */
    fun opened(nowMs: Long) {
        requireMonotonic(nowMs)
        connectedAtMs = nowMs
    }

    companion object {
        /** Opens one failure streak may make (Windows `LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS`). */
        const val LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS = 6

        /** How long a session must stay connected to end a streak without results. */
        const val HEALTHY_SESSION_MS = 30_000L

        private fun requireMonotonic(ms: Long) {
            require(ms >= 0) { "monotonic time must be non-negative" }
        }
    }
}
