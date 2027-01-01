package dev.screengoated.toolbox.mobile.service.dj

import android.annotation.SuppressLint
import android.content.Context
import android.content.MutableContextWrapper
import android.graphics.Color
import android.net.Uri
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import dev.screengoated.toolbox.mobile.BuildConfig
import dev.screengoated.toolbox.mobile.uiassets.ProductFonts
import dev.screengoated.toolbox.mobile.uiassets.VerifiedAssetPackStore
import java.io.ByteArrayInputStream
import java.io.File
import java.io.InputStream
import java.io.SequenceInputStream
import org.json.JSONObject

/** What the page wants from the phone. Everything arrives on the main thread. */
internal interface DjPageListener {
    fun order(message: String)

    /** A part of the file the page announced before. */
    fun piece(bytes: ByteArray)

    /** The page crashed or was ended by Android. */
    fun gone()
}

/** The DJ page, the same one as on Windows, in a WebView that can outlive its screen. */
@SuppressLint("SetJavaScriptEnabled", "RequiresFeature") // `supported` is checked before a page is made.
internal class DjPage(app: Context, private val files: File, private val listener: DjPageListener) {
    private val context = MutableContextWrapper(app)
    private var wire: JavaScriptReplyProxy? = null

    val view = WebView(context).apply {
        setBackgroundColor(Color.TRANSPARENT)
        overScrollMode = WebView.OVER_SCROLL_NEVER
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.mediaPlaybackRequiresUserGesture = false
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.setSupportZoom(false)
        settings.textZoom = 100
        // Music must go on while another app is in front.
        setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_IMPORTANT, false)
        webViewClient = Client(app)
    }

    init {
        if (BuildConfig.DEBUG) WebView.setWebContentsDebuggingEnabled(true)
        WebViewCompat.addWebMessageListener(view, WIRE, setOf(ORIGIN)) { _, message, _, isMainFrame, reply ->
            if (isMainFrame) hear(message, reply)
        }
        view.loadUrl("$ORIGIN/index.html")
    }

    /** The screen the page is on, or the app itself while it is on none. */
    fun standIn(screen: Context) {
        context.baseContext = screen
    }

    fun tell(news: JSONObject) {
        wire?.postMessage(news.toString())
    }

    fun play(music: ByteArray) {
        wire?.postMessage(music)
    }

    fun close() {
        wire = null
        view.destroy()
    }

    private fun hear(message: WebMessageCompat, reply: JavaScriptReplyProxy) {
        wire = reply
        when (message.type) {
            WebMessageCompat.TYPE_ARRAY_BUFFER -> listener.piece(message.arrayBuffer)
            else -> message.data?.let(listener::order)
        }
    }

    private inner class Client(private val app: Context) : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
            !isDjPage(request.url)

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
            val answer = request.url.takeIf(::isDjPage)?.path?.let(::open)
            return answer ?: WebResourceResponse("text/plain", "utf-8", 404, "Not found", null, null)
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            listener.gone()
            return true
        }

        private fun open(path: String): WebResourceResponse? {
            if (path == FONT) return ProductFonts.openWebFont(app)?.let { WebResourceResponse("font/woff", null, it) }
            val name = path.removePrefix("/")
            val file = VerifiedAssetPackStore.resolveSafeFile(files, name)?.takeIf(File::isFile) ?: return null
            return when (file.extension) {
                "html" -> WebResourceResponse("text/html", "utf-8", file.inputStream())
                "js" -> WebResourceResponse("text/javascript", "utf-8", file.inputStream())
                "css" -> WebResourceResponse("text/css", "utf-8", withLetters(file.inputStream()))
                else -> null
            }
        }
    }

    internal companion object {
        private const val HOST = "promptdj.screengoated.local"
        const val ORIGIN = "https://$HOST"
        private const val FONT = "/GoogleSansFlex.woff"

        /** The page calls this `window.ipc`, as on Windows. */
        private const val WIRE = "ipc"
        private const val LETTERS = "@font-face{font-family:'Google Sans Flex';font-weight:1 1000;" +
            "font-stretch:25% 151%;font-display:block;src:url($FONT)format('woff')}"

        /** An old WebView cannot carry the music. */
        fun supported(): Boolean = WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) &&
            WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_ARRAY_BUFFER)

        fun isDjPage(url: Uri): Boolean = url.scheme == "https" && url.encodedAuthority == HOST

        private fun withLetters(styles: InputStream): InputStream =
            SequenceInputStream(ByteArrayInputStream(LETTERS.toByteArray()), styles)
    }
}
