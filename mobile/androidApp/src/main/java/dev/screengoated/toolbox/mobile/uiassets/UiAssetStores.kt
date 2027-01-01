package dev.screengoated.toolbox.mobile.uiassets

import android.app.NotificationManager
import android.content.Context
import android.graphics.Typeface
import android.net.Uri
import android.util.Log
import android.webkit.WebResourceResponse
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import java.io.File
import java.io.FileInputStream
import java.io.InputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient

private const val TAG = "SGTUiAssets"
private const val FONTS_MANIFEST_ASSET = "ui-assets/fonts-v1.json"
private const val RESULT_ASSETS_MANIFEST_ASSET = "ui-assets/result-assets-v1.json"
private const val WEB_ASSETS_MANIFEST_ASSET = "ui-assets/android-web-assets-v1.json"

internal class InstallGate {
    private val nextAttempt = AtomicLong(Long.MIN_VALUE)

    fun begin(now: Long): Boolean {
        val next = nextAttempt.get()
        return now >= next && nextAttempt.compareAndSet(next, Long.MAX_VALUE)
    }

    fun failed(now: Long) {
        nextAttempt.set(now + TimeUnit.SECONDS.toNanos(10))
    }
}

internal object UiAssetStores {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val fonts = InstallGate()
    private val results = InstallGate()
    private val promptDjRemoval = InstallGate()

    @Volatile
    private var httpClient: OkHttpClient? = null

    fun warmInBackground(context: Context, client: OkHttpClient) {
        httpClient = client
        val ctx = context.applicationContext
        install(fonts) { ProductFonts.ensureInstalled(ctx, client) }
        install(results) { ResultAssets.ensureInstalled(ctx, client) }
        install(promptDjRemoval) { removePromptDjLeftovers(ctx) }
    }

    /** Prompt DJ left the app, but updated devices still hold its pack and notification channel. */
    private fun removePromptDjLeftovers(context: Context) {
        VerifiedAssetPackStore.removePack(context, "android-prompt-dj-web")
        context.getSystemService(NotificationManager::class.java).deleteNotificationChannel("sgt_dj_playback")
    }

    private fun install(gate: InstallGate, action: () -> Unit) {
        if (!gate.begin(System.nanoTime())) return
        scope.launch {
            runCatching(action).onFailure {
                gate.failed(System.nanoTime())
                Log.w(TAG, "Deferred UI asset install: ${it.message}")
            }
        }
    }

    internal fun requireHttpClient(): OkHttpClient =
        httpClient ?: OkHttpClient()

    internal fun retryMissing(context: Context) {
        httpClient?.let { warmInBackground(context, it) }
    }
}

@OptIn(ExperimentalTextApi::class)
internal object ProductFonts {
    private const val TTF_PATH = "google_sans_flex.ttf"
    private const val WOFF_PATH = "GoogleSansFlex.woff"

    @Volatile
    private var contractCache: UiAssetPackContract? = null

    @Volatile
    private var fontDir: File? = null

    @Volatile
    private var cachedTypeface: Typeface? = null

    private val _fontFileFlow = MutableStateFlow<File?>(null)
    val fontFileFlow: StateFlow<File?> = _fontFileFlow.asStateFlow()

    private val _roundedFamilyFlow = MutableStateFlow<FontFamily>(FontFamily.SansSerif)
    val roundedFamilyFlow: StateFlow<FontFamily> = _roundedFamilyFlow.asStateFlow()

    private data class FamilyKey(val file: File, val wdth: Float?, val weight: Int, val rond: Float?)

    /** A cached family has its typeface loaded, so only a missing one needs the file. */
    private val familyCache = ConcurrentHashMap<FamilyKey, FontFamily>()

    private fun contract(context: Context): UiAssetPackContract {
        contractCache?.let { return it }
        val bytes = context.applicationContext.assets.open(FONTS_MANIFEST_ASSET).use { it.readBytes() }
        return VerifiedAssetPackStore.parsePackContract(
            manifestBytes = bytes,
            sectionKey = "android",
            expectedId = "product-fonts-android",
            assetPrefix = "sgt-fonts-android-v1",
        ).also { contractCache = it }
    }

    fun ensureInstalled(context: Context, client: OkHttpClient): File {
        val dir = VerifiedAssetPackStore.ensureInstalled(context, client, contract(context))
        publish(dir)
        return dir
    }

    private fun publish(dir: File) {
        if (fontDir == dir && _fontFileFlow.value != null) return
        val ttf = File(dir, TTF_PATH)
        if (!ttf.isFile) return
        fontDir = dir
        familyCache.clear()
        cachedTypeface = runCatching { Typeface.createFromFile(ttf) }.getOrNull()
        _fontFileFlow.value = ttf
        _roundedFamilyFlow.value = roundedFamily(ttf)
    }

    fun roundedFamily(file: File? = _fontFileFlow.value): FontFamily {
        if (file == null) return FontFamily.SansSerif
        val key = FamilyKey(file, wdth = null, weight = 0, rond = null)
        familyCache[key]?.let { return it }
        if (!file.isFile) return FontFamily.SansSerif
        return familyCache.computeIfAbsent(key) { buildRoundedFamily(file) }
    }

    fun variableFamily(
        wdth: Float,
        weight: FontWeight = FontWeight.Normal,
        rond: Float? = null,
        file: File? = _fontFileFlow.value,
    ): FontFamily {
        if (file == null) return FontFamily.SansSerif
        val key = FamilyKey(file, wdth, weight.weight, rond)
        familyCache[key]?.let { return it }
        if (!file.isFile) return FontFamily.SansSerif
        return familyCache.computeIfAbsent(key) {
            val settings = buildList {
                if (weight != FontWeight.Normal || rond != null) {
                    add(FontVariation.weight(weight.weight))
                }
                if (rond != null) add(FontVariation.Setting("ROND", rond))
                add(FontVariation.Setting("wdth", wdth))
            }.toTypedArray()
            FontFamily(
                Font(
                    file = file,
                    weight = weight,
                    variationSettings = FontVariation.Settings(*settings),
                ),
            )
        }
    }

    fun typeface(context: Context? = null): Typeface? {
        cachedTypeface?.let { return it }
        context?.let(UiAssetStores::retryMissing)
        return cachedTypeface
    }

    fun openWebFont(context: Context? = null): InputStream? {
        if (fontDir == null && context != null) UiAssetStores.retryMissing(context)
        val file = fontDir?.let { File(it, WOFF_PATH) } ?: return null
        if (!file.isFile) return null
        return runCatching { FileInputStream(file) }.getOrNull()
    }

    fun interceptWebAssetRequest(url: Uri?, context: Context? = null): WebResourceResponse? {
        val path = url?.path ?: return null
        if (path.endsWith("/GoogleSansFlex.woff") || path == "GoogleSansFlex.woff") {
            val stream = openWebFont(context) ?: return null
            return WebResourceResponse("font/woff", null, stream)
        }
        val katexMarker = "/katex-fonts/"
        val markerIdx = path.indexOf(katexMarker)
        if (markerIdx >= 0) {
            val fileName = path.substring(markerIdx + katexMarker.length)
            val stream = ResultAssets.openKatexFont(fileName, context) ?: return null
            return WebResourceResponse("font/woff2", null, stream)
        }
        return null
    }

    private fun buildRoundedFamily(file: File): FontFamily {
        fun face(weight: FontWeight): Font = Font(
            file = file,
            weight = weight,
            variationSettings = FontVariation.Settings(
                FontVariation.weight(weight.weight),
                FontVariation.Setting("ROND", 100f),
            ),
        )
        return FontFamily(
            face(FontWeight.Normal),
            face(FontWeight.Medium),
            face(FontWeight.SemiBold),
            face(FontWeight.Bold),
            face(FontWeight.ExtraBold),
            face(FontWeight.Black),
        )
    }
}

internal object ResultAssets {
    const val GRIDJS_CSS = "gridjs/gridjs.min.css"
    const val GRIDJS_JS = "gridjs/gridjs.min.js"
    const val KATEX_CSS = "katex/katex.min.css"
    const val KATEX_JS = "katex/katex.min.js"

    @Volatile
    private var contractCache: UiAssetPackContract? = null

    @Volatile
    private var assetsDir: File? = null

    private val textCache = ConcurrentHashMap<String, String>()

    private fun contract(context: Context): UiAssetPackContract {
        contractCache?.let { return it }
        val bytes = context.applicationContext.assets.open(RESULT_ASSETS_MANIFEST_ASSET).use { it.readBytes() }
        return VerifiedAssetPackStore.parsePackContract(
            manifestBytes = bytes,
            sectionKey = "resultAssets",
            expectedId = "result-rendering-assets",
            assetPrefix = "sgt-result-assets-v1",
        ).also { contractCache = it }
    }

    fun ensureInstalled(context: Context, client: OkHttpClient): File {
        val dir = VerifiedAssetPackStore.ensureInstalled(context, client, contract(context))
        assetsDir = dir
        return dir
    }

    fun text(relativePath: String, context: Context? = null): String {
        textCache[relativePath]?.let { return it }
        if (assetsDir == null && context != null) UiAssetStores.retryMissing(context)
        val dir = assetsDir ?: return ""
        val file = VerifiedAssetPackStore.resolveSafeFile(dir, relativePath) ?: return ""
        if (!file.isFile) return ""
        val content = runCatching { file.readText(Charsets.UTF_8) }.getOrNull() ?: return ""
        textCache[relativePath] = content
        return content
    }

    fun openKatexFont(fileName: String, context: Context? = null): InputStream? {
        if (fileName.isEmpty() || '/' in fileName || '\\' in fileName || !fileName.endsWith(".woff2")) {
            return null
        }
        if (assetsDir == null && context != null) UiAssetStores.retryMissing(context)
        val dir = assetsDir ?: return null
        val file = VerifiedAssetPackStore.resolveSafeFile(dir, "katex/fonts/$fileName") ?: return null
        if (!file.isFile) return null
        return runCatching { FileInputStream(file) }.getOrNull()
    }
}

internal object AndroidWebAssets {
    @Volatile
    private var modelViewerContract: UiAssetPackContract? = null

    private fun loadContract(
        context: Context,
        sectionKey: String,
        expectedId: String,
        prefix: String,
    ): UiAssetPackContract {
        val bytes = context.applicationContext.assets.open(WEB_ASSETS_MANIFEST_ASSET).use { it.readBytes() }
        return VerifiedAssetPackStore.parsePackContract(
            manifestBytes = bytes,
            sectionKey = sectionKey,
            expectedId = expectedId,
            assetPrefix = prefix,
        )
    }

    suspend fun ensureModelViewer(context: Context): File = withContext(Dispatchers.IO) {
        val contract = modelViewerContract ?: loadContract(
            context, "creationModelViewer", "android-model-viewer-web", "sgt-android-model-viewer-v1",
        ).also { modelViewerContract = it }
        VerifiedAssetPackStore.ensureInstalled(context, UiAssetStores.requireHttpClient(), contract)
    }
}
