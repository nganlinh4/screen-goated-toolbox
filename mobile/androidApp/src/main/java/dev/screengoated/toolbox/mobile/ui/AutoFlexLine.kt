package dev.screengoated.toolbox.mobile.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import dev.screengoated.toolbox.mobile.uiassets.ProductFonts

private val condensedWidths = intArrayOf(100, 90, 80, 70, 62)
private val stretchedWidths = intArrayOf(100, 110, 120, 125)

/** Google Sans Flex family at a specific width-axis value. */
internal fun flexFontFamily(wdth: Int): FontFamily =
    ProductFonts.variableFamily(wdth = wdth.toFloat(), weight = FontWeight.Medium, rond = 100f)

/** Width-axis value of a step: negative steps condense, positive ones stretch. */
internal fun flexWidthForIndex(idx: Int): Int =
    if (idx < 0) condensedWidths[(-idx).coerceAtMost(condensedWidths.lastIndex)]
    else stretchedWidths[idx.coerceAtMost(stretchedWidths.lastIndex)]

/** Loads every step's typeface, which the first use of a step would otherwise do while laying out. */
internal fun loadFlexFonts() {
    for (idx in -condensedWidths.lastIndex..stretchedWidths.lastIndex) flexFontFamily(flexWidthForIndex(idx))
}

/** The widest step that fits, or the narrowest one when none does. */
internal fun widestFittingStep(fits: (Int) -> Boolean): Int =
    if (fits(0)) {
        (1..stretchedWidths.lastIndex).takeWhile(fits).lastOrNull() ?: 0
    } else {
        (-1 downTo -condensedWidths.lastIndex).firstOrNull(fits) ?: -condensedWidths.lastIndex
    }

/**
 * One line of text whose letters stretch or condense to fill the width it is given. A line
 * too long for the narrowest letters gets smaller ones.
 */
@Composable
internal fun AutoFlexLine(
    text: String,
    color: Color,
    modifier: Modifier = Modifier,
) {
    val style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.Medium)
    val measurer = rememberTextMeasurer(cacheSize = 0)
    var line by remember { mutableStateOf<TextLayoutResult?>(null) }
    Layout(
        modifier = modifier
            .semantics { this.text = AnnotatedString(text) }
            .clipToBounds()
            .drawBehind { line?.let { drawText(it, color) } },
    ) { _, constraints ->
        val room = constraints.maxWidth
        fun measure(step: Int, scale: Float = 1f) = measurer.measure(
            text = text,
            style = style.copy(
                fontFamily = flexFontFamily(flexWidthForIndex(step)),
                fontSize = style.fontSize * scale,
            ),
            softWrap = false,
            maxLines = 1,
            layoutDirection = layoutDirection,
            density = this,
        )
        val measured = HashMap<Int, TextLayoutResult>()
        val step = widestFittingStep { measured.getOrPut(it) { measure(it) }.size.width <= room }
        val widest = measured.getValue(step)
        val fitted = if (widest.size.width <= room) widest
        else measure(step, scale = room.toFloat() / widest.size.width)
        line = fitted
        layout(
            width = fitted.size.width.coerceIn(constraints.minWidth, constraints.maxWidth),
            height = fitted.size.height.coerceIn(constraints.minHeight, constraints.maxHeight),
        ) {}
    }
}
