package dev.screengoated.toolbox.mobile.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Test

class VerticalCarouselMaskTest {
    private val info = VcItemDrawInfo()
    private val mask = VcMaskShape(info, RoundedCornerShape(28.dp))

    private fun outline(visible: Rect): Outline {
        info.maskRectState = visible
        return mask.createOutline(Size(400f, 200f), LayoutDirection.Ltr, Density(1f))
    }

    @Test
    fun oneShapeFollowsTheVisiblePartAsARoundedRectangle() {
        val whole = (outline(Rect(0f, 0f, 400f, 200f)) as Outline.Rounded).roundRect
        assertEquals(Rect(0f, 0f, 400f, 200f), Rect(whole.left, whole.top, whole.right, whole.bottom))
        val edge = (outline(Rect(0f, 40f, 400f, 160f)) as Outline.Rounded).roundRect
        assertEquals(Rect(0f, 40f, 400f, 160f), Rect(edge.left, edge.top, edge.right, edge.bottom))
        assertEquals(28f, edge.topLeftCornerRadius.x, 0f)
    }

    @Test
    fun aHiddenItemHasNothingToShow() {
        assertEquals(Outline.Rectangle(Rect.Zero), outline(Rect(0f, 220f, 400f, 260f)))
    }
}
