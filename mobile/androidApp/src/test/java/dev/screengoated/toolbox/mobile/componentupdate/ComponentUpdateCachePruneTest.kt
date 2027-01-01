package dev.screengoated.toolbox.mobile.componentupdate

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ComponentUpdateCachePruneTest {
    @Test
    fun store65_prunesAndStillLoads() {
        val names = (1..65).map(::catalogName)
        val newest = catalogName(65)

        val pruned = cachedCatalogsToPrune(names, keep = newest)

        assertEquals(61, pruned.size)
        assertEquals(listOf(62, 63, 64, 65).map(::catalogName), names - pruned.toSet())
        assertFalse(newest in pruned)
    }

    @Test
    fun justStoredCatalogIsNeverPruned() {
        val names = (1..10).map(::catalogName)
        val stored = catalogName(2)

        val kept = names - cachedCatalogsToPrune(names, keep = stored).toSet()

        assertEquals(listOf(2, 7, 8, 9, 10).map(::catalogName), kept)
    }

    @Test
    fun launchesRepeatACompletedCheckOnlyAfterTheInterval() {
        val now = 1_800_000_000_000
        assertFalse(isRecentCheck(checkedAt = 0, now))
        assertTrue(isRecentCheck(checkedAt = now - LAUNCH_CHECK_INTERVAL_MS + 1, now))
        assertFalse(isRecentCheck(checkedAt = now - LAUNCH_CHECK_INTERVAL_MS, now))
        assertFalse(isRecentCheck(checkedAt = now + 1, now))
    }

    private fun catalogName(sequence: Int) =
        "sgt-component-catalog-v%06d-0123456789abcdef.json".format(sequence)
}
