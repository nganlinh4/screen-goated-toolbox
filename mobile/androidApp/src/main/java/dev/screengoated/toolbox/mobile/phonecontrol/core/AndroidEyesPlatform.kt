package dev.screengoated.toolbox.mobile.phonecontrol.core

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioManager
import android.util.DisplayMetrics
import android.view.Display
import android.view.WindowManager
import dev.screengoated.toolbox.mobile.phonecontrol.overlay.PhoneControlOverlayExclusion
import dev.screengoated.toolbox.mobile.phonecontrol.provider.PhoneControlArtifactStore
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.PhoneControlAccessibilityProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.AndroidChromeCdpProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.browser.BrowserProviderOutcome
import dev.screengoated.toolbox.mobile.phonecontrol.provider.grounding.VisualGroundingProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.grounding.VisualGroundingResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.visual.PhoneControlVisualProvider
import dev.screengoated.toolbox.mobile.phonecontrol.provider.visual.VisualProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import dev.screengoated.toolbox.mobile.phonecontrol.session.encodePhoneControlScreenImage
import kotlin.math.max
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull

internal data class EyesCapturedFrame(
    val screen: CoreScreen,
    val jpegBytes: ByteArray,
    val glanceBytes: ByteArray,
    val visualRevision: Long? = null,
)

/**
 * Uses the capture's non-empty `cropBounds` as [CoreScreen.area] so `0..1000`
 * model coordinates map accurately back to display pixels on partial/window captures.
 */
internal fun resolveCapturedScreen(
    displayScreen: CoreScreen,
    cropBounds: TargetBounds?,
): CoreScreen {
    if (cropBounds == null) return displayScreen
    val cropArea = CoreArea.fromEdges(
        cropBounds.left,
        cropBounds.top,
        cropBounds.right,
        cropBounds.bottom,
    )
    return if (cropArea.isEmpty()) displayScreen else displayScreen.copy(area = cropArea)
}

internal data class CdpPageSnapshot(
    val fullText: String,
    val url: String?,
    val truncated: Boolean,
)

internal data class GroundedHit(
    val name: String,
    val area: CoreArea,
    val modelPoint: Pair<Float, Float>,
)

/** Testable platform seam backing [AndroidHostEyes]. */
internal interface EyesPlatform {
    fun activeScreen(): CoreScreen
    suspend fun observeAccessibility(): AccessibilityObservation?
    suspend fun captureCleanFrame(): EyesCapturedFrame?
    suspend fun cropFrame(screen: CoreScreen, boxNorm: DoubleArray): ByteArray?
    suspend fun readCdpPage(): CdpPageSnapshot?
    suspend fun cdpTabs(): List<CoreTabSummary>
    suspend fun groundTarget(name: String, context: String): GroundedHit?
    fun mediaSummary(): String?
}

internal class AndroidEyesPlatform(
    context: Context,
    private val cdpProvider: AndroidChromeCdpProvider?,
    private val artifacts: PhoneControlArtifactStore?,
    private val groundingProvider: VisualGroundingProvider?,
) : EyesPlatform {
    private val appContext = context.applicationContext

    override fun activeScreen(): CoreScreen {
        val wm = appContext.getSystemService(WindowManager::class.java)
        val metrics = DisplayMetrics()
        val (w, h) = if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R && wm != null) {
            val bounds = wm.currentWindowMetrics.bounds
            bounds.width() to bounds.height()
        } else {
            @Suppress("DEPRECATION")
            val display: Display? = wm?.defaultDisplay
            @Suppress("DEPRECATION")
            display?.getRealMetrics(metrics)
            metrics.widthPixels to metrics.heightPixels
        }
        return CoreScreen(
            area = CoreArea(0, 0, max(1, w), max(1, h)),
            number = 1,
            count = 1,
        )
    }

    override suspend fun observeAccessibility(): AccessibilityObservation? =
        (PhoneControlAccessibilityProvider.observe(MAX_OBSERVE_ELEMENTS)
            as? AccessibilityProviderResult.Success)?.value

    override suspend fun captureCleanFrame(): EyesCapturedFrame? {
        val frame = (PhoneControlVisualProvider.look() as? VisualProviderResult.Success)?.value
            ?: (PhoneControlVisualProvider.captureStreamingFrame() as? VisualProviderResult.Success)?.value
            ?: return null
        val screen = resolveCapturedScreen(activeScreen(), frame.identity.cropBounds)
        val glance = computeGlanceFromJpeg(frame.imageBytes, screen)
        return EyesCapturedFrame(
            screen = screen,
            jpegBytes = frame.imageBytes,
            glanceBytes = glance,
            visualRevision = frame.identity.visualRevision,
        )
    }

    override suspend fun cropFrame(screen: CoreScreen, boxNorm: DoubleArray): ByteArray? {
        val captured = captureCleanFrame() ?: return null
        val bitmap = BitmapFactory.decodeByteArray(captured.jpegBytes, 0, captured.jpegBytes.size)
            ?: return null
        return try {
            val w = bitmap.width
            val h = bitmap.height
            val left = (boxNorm[0].coerceIn(0.0, 1000.0) / 1000.0 * w).toInt().coerceIn(0, max(0, w - 1))
            val top = (boxNorm[1].coerceIn(0.0, 1000.0) / 1000.0 * h).toInt().coerceIn(0, max(0, h - 1))
            val right = (boxNorm[2].coerceIn(0.0, 1000.0) / 1000.0 * w).toInt().coerceIn(left + 1, w)
            val bottom = (boxNorm[3].coerceIn(0.0, 1000.0) / 1000.0 * h).toInt().coerceIn(top + 1, h)
            val cropped = Bitmap.createBitmap(bitmap, left, top, right - left, bottom - top)
            try {
                encodePhoneControlScreenImage(cropped)
            } finally {
                if (cropped !== bitmap) cropped.recycle()
            }
        } finally {
            bitmap.recycle()
        }
    }

    override suspend fun readCdpPage(): CdpPageSnapshot? {
        val cdp = cdpProvider?.takeIf(AndroidChromeCdpProvider::hasBoundTarget) ?: return null
        val outcome: BrowserProviderOutcome = cdp.readPage(includePreview = true)
        if (outcome.code != "ok") return null
        val page = outcome.data["page"] as? JsonObject ?: return null
        val artifactId = (outcome.data["artifact"] as? JsonObject)
            ?.get("id")?.let { (it as? JsonPrimitive)?.contentOrNull }
        val fullText = artifactId?.let { id ->
            artifacts?.get(id)?.bytes?.toString(Charsets.UTF_8)
        } ?: (page["text"] as? JsonPrimitive)?.contentOrNull.orEmpty()
        val url = (page["url"] as? JsonPrimitive)?.contentOrNull?.takeIf(String::isNotBlank)
        val complete = (page["capture_complete"] as? JsonPrimitive)?.booleanOrNull ?: true
        return CdpPageSnapshot(fullText = fullText, url = url, truncated = !complete)
    }

    override suspend fun cdpTabs(): List<CoreTabSummary> {
        val cdp = cdpProvider ?: return emptyList()
        val outcome = runCatching { cdp.tabs() }.getOrNull() ?: return emptyList()
        if (outcome.code != "ok") return emptyList()
        val tabs = outcome.data["tabs"] as? JsonArray ?: return emptyList()
        return tabs.mapNotNull { entry ->
            val obj = entry as? JsonObject ?: return@mapNotNull null
            val title = (obj["title"] as? JsonPrimitive)?.contentOrNull.orEmpty()
            val active = (obj["active"] as? JsonPrimitive)?.booleanOrNull == true
            val id = (obj["id"] as? JsonPrimitive)?.longOrNull ?: 0L
            CoreTabSummary(title = title, selected = active, ownerHandle = id)
        }
    }

    override suspend fun groundTarget(name: String, context: String): GroundedHit? {
        val grounder = groundingProvider ?: return null
        val result = grounder.locate(name, context)
        if (result !is VisualGroundingResult.Success) return null
        val point = result.value.mark.point
        val screen = activeScreen()
        val modelPt = screen.toModel(point.centerX, point.centerY)
        return GroundedHit(
            name = point.label,
            area = CoreArea.fromEdges(point.bounds.left, point.bounds.top, point.bounds.right, point.bounds.bottom),
            modelPoint = modelPt.first.toFloat() to modelPt.second.toFloat(),
        )
    }

    override fun mediaSummary(): String? {
        val audio = appContext.getSystemService(AudioManager::class.java) ?: return null
        return if (audio.isMusicActive) "audio_playing" else null
    }

    private fun computeGlanceFromJpeg(jpegBytes: ByteArray, screen: CoreScreen): ByteArray {
        val raw = ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT)
        val decoded = BitmapFactory.decodeByteArray(jpegBytes, 0, jpegBytes.size) ?: return raw
        val scaled = Bitmap.createScaledBitmap(
            decoded,
            CoreScreen.GLANCE_WIDTH,
            CoreScreen.GLANCE_HEIGHT,
            true,
        )
        try {
            val overlay = PhoneControlOverlayExclusion.currentCaptureBounds()
            val sw = max(1, screen.area.width)
            val sh = max(1, screen.area.height)
            val pixels = IntArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT)
            scaled.getPixels(pixels, 0, CoreScreen.GLANCE_WIDTH, 0, 0, CoreScreen.GLANCE_WIDTH, CoreScreen.GLANCE_HEIGHT)
            for (y in 0 until CoreScreen.GLANCE_HEIGHT) {
                val py = screen.area.top + (y * sh / CoreScreen.GLANCE_HEIGHT)
                for (x in 0 until CoreScreen.GLANCE_WIDTH) {
                    val idx = y * CoreScreen.GLANCE_WIDTH + x
                    val px = screen.area.left + (x * sw / CoreScreen.GLANCE_WIDTH)
                    if (overlay != null && px in overlay.left until overlay.right && py in overlay.top until overlay.bottom) {
                        raw[idx] = CoreScreen.UNSEEN
                    } else {
                        val c = pixels[idx]
                        val r = (c ushr 16) and 0xFF
                        val g = (c ushr 8) and 0xFF
                        val b = c and 0xFF
                        val luma = ((r * 299 + g * 587 + b * 114) / 1000).coerceIn(0, 254)
                        raw[idx] = luma.toByte()
                    }
                }
            }
        } finally {
            if (scaled !== decoded) scaled.recycle()
            decoded.recycle()
        }
        return raw
    }

    private companion object {
        const val MAX_OBSERVE_ELEMENTS = 400
    }
}
