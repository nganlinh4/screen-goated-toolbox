package dev.screengoated.toolbox.mobile.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import dev.screengoated.toolbox.mobile.shared.live.SessionPhase
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/**
 * False for shell pager pages that are composed (warm) but not the settled page, so their
 * decorative loops stop scheduling morphs instead of recomposing off-screen tiles forever.
 */
internal val LocalShellPageActive = compositionLocalOf { true }

internal fun shellPageActive(page: Int, settledPage: Int): Boolean = page == settledPage

private const val WARM_PAGE_GAP_MS = 150L

/**
 * How many pages on each side of the current one stay composed. It starts at none, so the first
 * frame builds only the visible page, then grows one at a time to spread out the remaining work.
 */
@Composable
internal fun rememberWarmPageCount(limit: Int): Int {
    var warm by remember { mutableIntStateOf(0) }
    LaunchedEffect(limit) {
        withContext(Dispatchers.Default) { loadFlexFonts() }
        while (warm < limit) {
            delay(WARM_PAGE_GAP_MS)
            warm++
        }
    }
    return warm
}

private val runningPhases = setOf(SessionPhase.STARTING, SessionPhase.LISTENING, SessionPhase.TRANSLATING)

/** The only Live Translate fact the shell pages render; avoids passing the whole session state. */
internal fun SessionPhase.isLiveSessionRunning(): Boolean = this in runningPhases
