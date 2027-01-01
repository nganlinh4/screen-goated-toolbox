package dev.screengoated.toolbox.mobile.phonecontrol.overlay

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Color
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import dev.screengoated.toolbox.mobile.phonecontrol.GeneratedPhoneControlContract
import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog
import dev.screengoated.toolbox.mobile.service.overlay.NO_TAP_TINT_CSS
import dev.screengoated.toolbox.mobile.service.overlay.configureOverlayWebViewRendering
import dev.screengoated.toolbox.mobile.ui.icons.MaterialSymbolSvgs
import java.net.URI
import kotlin.math.ceil
import kotlin.math.floor
import org.json.JSONObject

internal const val PHONE_CONTROL_ORB_ORIGIN =
    "file:///android_asset/phone_control"
internal const val PHONE_CONTROL_ORB_FONT_URL =
    "file:///android_asset/GoogleSansFlex.woff"
internal const val PHONE_CONTROL_ORB_RENDERER_CSS = """
    @font-face {
      font-family:'Google Sans Flex';
      font-style:normal;
      font-weight:1 1000;
      font-stretch:25% 151%;
      font-display:swap;
      src:url('$PHONE_CONTROL_ORB_FONT_URL') format('woff');
    }
    $NO_TAP_TINT_CSS
    #c{pointer-events:none!important}
    #cmd{display:none!important}
"""

internal fun isPhoneControlOrbFontRequest(url: String, method: String): Boolean {
    if (method != "GET") return false
    val uri = runCatching { URI(url) }.getOrNull() ?: return false
    return uri.scheme == "file" &&
        uri.rawAuthority == null &&
        uri.rawPath == "/android_asset/GoogleSansFlex.woff" &&
        uri.rawQuery == null &&
        uri.rawFragment == null
}

internal data class PhoneControlOrbPlacement(
    val centerXFraction: Float,
    val centerYFraction: Float,
    val magnification: Float,
)

@SuppressLint("SetJavaScriptEnabled")
internal class PhoneControlOrbView(
    context: Context,
    private val onRendererGone: (PhoneControlOrbView, Boolean) -> Unit,
    private val onVisibleRegionChanged: (PhoneControlOrbView, OverlayBounds?) -> Unit,
) : WebView(context) {
    private var ready = false
    private var fontCheckStarted = false
    private var disposed = false
    private var visual: PhoneControlOverlayVisual? = null
    private var placement: PhoneControlOrbPlacement? = null
    private var appliedVisual: PhoneControlOverlayVisual? = null
    private var appliedPlacement: PhoneControlOrbPlacement? = null
    private var renderScheduled = false
    private var dismissAnimating = false

    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        isFocusable = false
        isFocusableInTouchMode = false
        setBackgroundColor(Color.TRANSPARENT)
        background = null
        isHorizontalScrollBarEnabled = false
        isVerticalScrollBarEnabled = false
        overScrollMode = OVER_SCROLL_NEVER
        configureOverlayWebViewRendering(this)
        alpha = 0f
        settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = false
            allowFileAccess = true
            allowContentAccess = false
            blockNetworkLoads = true
            cacheMode = android.webkit.WebSettings.LOAD_NO_CACHE
        }
        webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(
                view: WebView?,
                request: WebResourceRequest?,
            ): android.webkit.WebResourceResponse? {
                if (request != null && isPhoneControlOrbFontRequest(request.url.toString(), request.method)) {
                    dev.screengoated.toolbox.mobile.uiassets.ProductFonts
                        .openWebFont(context.applicationContext)
                        ?.let { return android.webkit.WebResourceResponse("font/woff", null, it) }
                }
                return super.shouldInterceptRequest(view, request)
            }

            override fun shouldOverrideUrlLoading(
                view: WebView?,
                request: WebResourceRequest?,
            ): Boolean = true

            override fun onPageFinished(view: WebView?, url: String?) {
                if (url?.startsWith(PHONE_CONTROL_ORB_ORIGIN) == true) {
                    post { awaitProductFont() }
                }
            }

            override fun onRenderProcessGone(
                view: WebView?,
                detail: RenderProcessGoneDetail?,
            ): Boolean {
                val crashed = detail?.didCrash() == true
                PhoneControlLog.e(TAG, "renderer_gone crashed=$crashed")
                post { if (!disposed) onRendererGone(this@PhoneControlOrbView, crashed) }
                return true
            }
        }
        addJavascriptInterface(OrbBridge(), IPC_BRIDGE)
        loadDataWithBaseURL(
            "$PHONE_CONTROL_ORB_ORIGIN/",
            canonicalRenderer(),
            "text/html",
            "utf-8",
            null,
        )
    }

    fun render(next: PhoneControlOverlayVisual, nextPlacement: PhoneControlOrbPlacement) {
        visual = next
        placement = nextPlacement
        scheduleVisualApply()
    }

    fun animateDismiss() {
        if (disposed) return
        dismissAnimating = true
        if (ready) {
            evaluateJavascript("window.cc.hide();", null)
        } else {
            alpha = 0f
        }
    }

    fun dispose() {
        if (disposed) return
        disposed = true
        ready = false
        renderScheduled = false
        onVisibleRegionChanged(this, null)
        removeJavascriptInterface(IPC_BRIDGE)
        stopLoading()
        destroy()
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        if (width == oldWidth && height == oldHeight) return
        appliedPlacement = null
        scheduleVisualApply()
    }

    private fun scheduleVisualApply() {
        if (disposed || dismissAnimating || !ready || renderScheduled) return
        renderScheduled = true
        postOnAnimation {
            renderScheduled = false
            if (disposed || dismissAnimating || !ready) return@postOnAnimation
            applyVisual(visual ?: return@postOnAnimation, placement ?: return@postOnAnimation)
        }
    }

    private fun canonicalRenderer(): String = context.assets
        .open(GeneratedPhoneControlContract.ORB_ASSET_PATH)
        .bufferedReader(Charsets.UTF_8)
        .use { it.readText() }
        .replace("/*FONT_CSS*/", PHONE_CONTROL_ORB_RENDERER_CSS)
        .replace("/*CMD_PLACEHOLDER*/", "")
        .let(MaterialSymbolSvgs.fromAssets(context)::resolveSlots)

    private fun applyVisual(
        next: PhoneControlOverlayVisual,
        nextPlacement: PhoneControlOrbPlacement,
    ) {
        if (disposed) return
        val previous = appliedVisual
        val commands = mutableListOf<String>()
        if (appliedPlacement != nextPlacement) {
            commands += "window.cc.configurePlacement({" +
                "mag:${nextPlacement.magnification}," +
                "cxFrac:${nextPlacement.centerXFraction}," +
                "cyFrac:${nextPlacement.centerYFraction}})"
        }
        if (previous == null) commands += "window.cc.show()"
        if (previous?.stateLabel != next.stateLabel) {
            commands += "window.cc.setState(${JSONObject.quote(next.stateLabel)})"
        }
        if (previous?.iconOverride != next.iconOverride) {
            val icon = next.iconOverride?.let(JSONObject::quote) ?: "null"
            commands += "window.cc.setIcon($icon)"
        }
        if (previous?.caption != next.caption) {
            commands += "window.cc.setCaption(${JSONObject.quote(next.caption)})"
        }
        if (previous?.listeningLevel != next.listeningLevel) {
            commands += "window.cc.setAudio(${next.listeningLevel.coerceIn(0f, 1f)})"
        }
        if (commands.isNotEmpty()) {
            evaluateJavascript(commands.joinToString(separator = ";", postfix = ";"), null)
        }
        appliedVisual = next
        appliedPlacement = nextPlacement
    }

    private inner class OrbBridge {
        @JavascriptInterface
        fun postMessage(payload: String) {
            val message = runCatching { JSONObject(payload) }.getOrNull() ?: return
            when (message.optString("type")) {
                "orbReady" -> post {
                    if (disposed) return@post
                    awaitProductFont()
                }
                "orbFontReady" -> finishRendererSetup(message.optBoolean("loaded"))
                "orbRegion" -> publishVisibleRegion(message)
            }
        }

        private fun publishVisibleRegion(message: JSONObject) {
            val region = rendererRegionInView(message) ?: return
            post {
                if (!disposed) onVisibleRegionChanged(this@PhoneControlOrbView, region)
            }
        }
    }

    private fun awaitProductFont() {
        if (disposed || ready || fontCheckStarted) return
        fontCheckStarted = true
        evaluateJavascript(
            """
            (() => {
              const report = loaded => ipc.postMessage(JSON.stringify({type:'orbFontReady', loaded}));
              if (!document.fonts) { report(false); return; }
              Promise.race([
                document.fonts.load('450 17px "Google Sans Flex"').then(faces => faces.length > 0),
                new Promise(resolve => setTimeout(() => resolve(false), 3000))
              ]).then(report, () => report(false));
            })();
            """.trimIndent(),
            null,
        )
        postDelayed({ finishRendererSetup(fontLoaded = false) }, FONT_READY_TIMEOUT_MS + 500L)
    }

    private fun finishRendererSetup(fontLoaded: Boolean) {
        post {
            if (disposed || ready) return@post
            ready = true
            alpha = 1f
            scheduleVisualApply()
            if (!fontLoaded) {
                PhoneControlLog.e(TAG, "renderer_font_unavailable family=google_sans_flex")
            }
            PhoneControlLog.i(
                TAG,
                "renderer_ready source=canonical_windows surface=full_display " +
                    "font=${if (fontLoaded) "google_sans_flex" else "fallback"}",
            )
        }
    }

    private fun rendererRegionInView(message: JSONObject): OverlayBounds? {
        val viewportWidth = message.optDouble("viewportW")
        val viewportHeight = message.optDouble("viewportH")
        val x = message.optDouble("x")
        val y = message.optDouble("y")
        val regionWidth = message.optDouble("w")
        val regionHeight = message.optDouble("h")
        if (!listOf(
                viewportWidth,
                viewportHeight,
                x,
                y,
                regionWidth,
                regionHeight,
            ).all(Double::isFinite) ||
            viewportWidth <= 0.0 ||
            viewportHeight <= 0.0 ||
            regionWidth <= 0.0 ||
            regionHeight <= 0.0 ||
            width <= 0 ||
            height <= 0
        ) {
            return null
        }
        return scaleRendererRegion(
            x = x,
            y = y,
            regionWidth = regionWidth,
            regionHeight = regionHeight,
            viewportWidth = viewportWidth,
            viewportHeight = viewportHeight,
            viewWidth = width,
            viewHeight = height,
        )
    }

    private companion object {
        const val TAG = "SGTPhoneControlOverlay"
        const val IPC_BRIDGE = "ipc"
        const val FONT_READY_TIMEOUT_MS = 3_000L
    }
}

internal fun scaleRendererRegion(
    x: Double,
    y: Double,
    regionWidth: Double,
    regionHeight: Double,
    viewportWidth: Double,
    viewportHeight: Double,
    viewWidth: Int,
    viewHeight: Int,
): OverlayBounds? {
    if (viewportWidth <= 0.0 ||
        viewportHeight <= 0.0 ||
        regionWidth <= 0.0 ||
        regionHeight <= 0.0 ||
        viewWidth <= 0 ||
        viewHeight <= 0
    ) {
        return null
    }
    val left = floor(x * viewWidth / viewportWidth).toInt().coerceIn(0, viewWidth)
    val top = floor(y * viewHeight / viewportHeight).toInt().coerceIn(0, viewHeight)
    val right = ceil((x + regionWidth) * viewWidth / viewportWidth)
        .toInt()
        .coerceIn(0, viewWidth)
    val bottom = ceil((y + regionHeight) * viewHeight / viewportHeight)
        .toInt()
        .coerceIn(0, viewHeight)
    return if (right > left && bottom > top) {
        OverlayBounds(left, top, right, bottom)
    } else {
        null
    }
}
