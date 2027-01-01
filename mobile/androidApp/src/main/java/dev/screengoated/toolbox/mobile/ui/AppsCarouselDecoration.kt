@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package dev.screengoated.toolbox.mobile.ui

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialShapes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.graphics.shapes.Morph
import androidx.graphics.shapes.RoundedPolygon
import androidx.graphics.shapes.toPath
import dev.screengoated.toolbox.mobile.ui.theme.SgtExtendedColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

internal data class AppSlot(val colorToken: (SgtExtendedColors) -> Color)

private data class ShapeInstance(
    val shape: RoundedPolygon,
    val xFrac: Float, val yFrac: Float,
    val sizeFrac: Float, val alpha: Float,
    val rotation: Float,
)

/** Getters, because building a polygon is slow and one screen uses only some of them. */
private val decoShapes = listOf<() -> RoundedPolygon>(
    { MaterialShapes.Arch }, { MaterialShapes.Arrow }, { MaterialShapes.Boom },
    { MaterialShapes.Bun }, { MaterialShapes.Burst }, { MaterialShapes.Circle },
    { MaterialShapes.ClamShell }, { MaterialShapes.Clover4Leaf }, { MaterialShapes.Clover8Leaf },
    { MaterialShapes.Cookie12Sided }, { MaterialShapes.Cookie4Sided },
    { MaterialShapes.Cookie6Sided }, { MaterialShapes.Cookie7Sided },
    { MaterialShapes.Cookie9Sided }, { MaterialShapes.Diamond }, { MaterialShapes.Fan },
    { MaterialShapes.Flower }, { MaterialShapes.Gem }, { MaterialShapes.Ghostish },
    { MaterialShapes.Heart }, { MaterialShapes.Oval }, { MaterialShapes.Pentagon },
    { MaterialShapes.Pill }, { MaterialShapes.PixelCircle }, { MaterialShapes.PixelTriangle },
    { MaterialShapes.Puffy }, { MaterialShapes.PuffyDiamond }, { MaterialShapes.SemiCircle },
    { MaterialShapes.Slanted }, { MaterialShapes.SoftBoom }, { MaterialShapes.SoftBurst },
    { MaterialShapes.Square }, { MaterialShapes.Sunny }, { MaterialShapes.Triangle },
    { MaterialShapes.VerySunny },
)

/** What one shape currently is: [to] at rest, or on its way there through [morph]. */
private class Morphing(
    val to: RoundedPolygon,
    val morph: Morph?,
    val generation: Int,
    val spinDelta: Float,
) {
    /** The animation runs 0 to 1 for odd generations and back to 0 for even ones. */
    val target: Float get() = (generation % 2).toFloat()

    fun progress(animated: Float): Float = if (generation % 2 == 0) 1f - animated else animated
}

/**
 * Keeps a shape's path between frames, so only a shape that is morphing is rebuilt. Animation
 * values are read here, in the draw scope: a running spring redraws without recomposing the tile.
 */
private class ShapeOutline {
    private val path = Path()
    private var source: Morphing? = null
    private var progress = Float.NaN
    private var center = Offset.Zero
    private var extent = 1f

    fun DrawScope.drawShape(
        instance: ShapeInstance,
        morphing: Morphing,
        animated: State<Float>,
        spin: State<Float>,
        color: Color,
    ) {
        val target = size.minDimension * instance.sizeFrac
        if (target < 1f) return
        update(morphing, if (morphing.morph == null) 0f else morphing.progress(animated.value))
        val zoom = target / extent
        withTransform({
            translate(size.width * instance.xFrac, size.height * instance.yFrac)
            rotate(spin.value, Offset.Zero)
            scale(zoom, zoom, Offset.Zero)
            translate(-center.x, -center.y)
        }) {
            drawPath(path, color.copy(alpha = instance.alpha))
        }
    }

    private fun update(morphing: Morphing, newProgress: Float) {
        if (source === morphing && progress == newProgress) return
        source = morphing
        progress = newProgress
        if (morphing.morph == null) {
            morphing.to.toPath(path.asAndroidPath())
        } else {
            morphing.morph.toPath(newProgress, path.asAndroidPath())
        }
        val bounds = path.getBounds()
        center = bounds.center
        extent = maxOf(bounds.width, bounds.height).takeIf { it > 0f } ?: 1f
    }
}

/** Place shapes with collision detection — no overlapping. */
private fun generateNonOverlappingShapes(seed: Long): List<ShapeInstance> {
    val rng = java.util.Random(seed)
    val placed = mutableListOf<ShapeInstance>()
    var attempts = 0
    while (placed.size < 6 && attempts < 80) {
        attempts++
        val sizeFrac = 0.15f + rng.nextFloat() * 0.75f // tiny to huge
        val xFrac = -0.05f + rng.nextFloat() * 1.10f   // allow overflow left/right
        val yFrac = -0.10f + rng.nextFloat() * 1.20f    // allow overflow top/bottom
        val collides = placed.any { other ->
            val dx = xFrac - other.xFrac
            val dy = yFrac - other.yFrac
            val minDist = (sizeFrac + other.sizeFrac) * 0.32f
            dx * dx + dy * dy < minDist * minDist
        }
        if (!collides) {
            placed.add(ShapeInstance(
                shape = decoShapes[rng.nextInt(decoShapes.size)](),
                xFrac = xFrac, yFrac = yFrac,
                sizeFrac = sizeFrac,
                alpha = 0.10f + rng.nextFloat() * 0.16f,
                rotation = rng.nextFloat() * 360f,
            ))
        }
    }
    return placed
}

/**
 * Non-overlapping shapes with smooth morphing + slight spin + spring bounce.
 * Each shape periodically morphs to another MaterialShape and turns slightly on the way.
 * Idle: morph every 3-6s. Scrolling/active: morph every 0.8-1.6s.
 */
@Composable
internal fun AnimatedShapesCanvas(
    color: Color,
    seed: Long,
    modifier: Modifier = Modifier,
    isScrolling: Boolean = false,
) {
    val placements = remember(seed) { generateNonOverlappingShapes(seed) }
    val drawings = placements.mapIndexed { i, instance -> rememberShapeDrawing(i, instance, seed, isScrolling) }
    Canvas(modifier = modifier.fillMaxSize()) {
        drawings.forEach { draw -> draw(color) }
    }
}

@Composable
private fun rememberShapeDrawing(
    index: Int,
    instance: ShapeInstance,
    seed: Long,
    isScrolling: Boolean,
): DrawScope.(Color) -> Unit {
    // A warm but off-screen shell page keeps its last shape and schedules no morphs.
    val pageActive = LocalShellPageActive.current
    var morphing by remember { mutableStateOf(Morphing(instance.shape, null, 0, 0f)) }
    val intervalMs = if (isScrolling) (800L + index * 200L) else (3000L + index * 1500L)
    LaunchedEffect(isScrolling, index, pageActive) {
        if (!pageActive) return@LaunchedEffect
        val rng = java.util.Random(seed + index * 17L)
        while (true) {
            delay(intervalMs)
            val from = morphing
            val next = decoShapes[rng.nextInt(decoShapes.size)]
            val spinDelta = (rng.nextFloat() - 0.5f) * 30f // ±15° spin during morph
            // Matching two shapes is slow enough to drop a frame on the main thread.
            morphing = withContext(Dispatchers.Default) {
                val to = next()
                Morphing(to, Morph(from.to, to), from.generation + 1, spinDelta)
            }
        }
    }

    val progress = animateFloatAsState(
        targetValue = morphing.target,
        animationSpec = spring(
            dampingRatio = Spring.DampingRatioNoBouncy,
            stiffness = Spring.StiffnessVeryLow,
        ),
        label = "morph-$index",
    )
    val spin = animateFloatAsState(
        targetValue = instance.rotation + morphing.spinDelta * morphing.generation,
        animationSpec = spring(
            dampingRatio = Spring.DampingRatioMediumBouncy,
            stiffness = Spring.StiffnessLow,
        ),
        label = "spin-$index",
    )
    val outline = remember { ShapeOutline() }
    val current = morphing
    return { color -> with(outline) { drawShape(instance, current, progress, spin, color) } }
}
