package dev.screengoated.toolbox.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class AutoFlexLineTest {
    @Test
    fun widthSteps_condenseAndStretchWithinTheFontAxis() {
        assertEquals(
            listOf(62, 62, 70, 80, 90, 100, 110, 120, 125, 125),
            (-5..4).map(::flexWidthForIndex),
        )
    }

    @Test
    fun aLineTakesTheWidestStepThatFits() {
        fun widthFor(room: Int) = flexWidthForIndex(widestFittingStep { flexWidthForIndex(it) <= room })

        assertEquals(125, widthFor(room = 200))
        assertEquals(110, widthFor(room = 115))
        assertEquals(100, widthFor(room = 100))
        assertEquals(90, widthFor(room = 99))
        assertEquals(62, widthFor(room = 65))
        assertEquals("nothing fits, so the narrowest is closest", 62, widthFor(room = 10))
    }
}
