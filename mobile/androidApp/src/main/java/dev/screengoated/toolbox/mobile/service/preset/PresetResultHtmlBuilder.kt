package dev.screengoated.toolbox.mobile.service.preset

import android.content.Context
import dev.screengoated.toolbox.mobile.service.overlay.fillOverlayTemplate
import dev.screengoated.toolbox.mobile.service.overlay.overlayFontCss

internal data class PresetResultHtmlSettings(
    val isDark: Boolean,
)

/**
 * The JavaScript port of AndroidX graphics-shapes behind the loading
 * indicator, one asset per upstream source file in dependency order. Each part
 * keeps the Apache-2.0 notice of the source it was ported from, and the parts
 * are inlined into one script.
 */
internal val M3E_LOADING_LIBRARY_PARTS = listOf(
    "m3e_loading_indicator_utils.js",
    "m3e_loading_indicator_cubic.js",
    "m3e_loading_indicator_float_mapping.js",
    "m3e_loading_indicator_feature_mapper.js",
    "m3e_loading_indicator_measured_polygon.js",
    "m3e_loading_indicator_rounded_polygon.js",
    "m3e_loading_indicator_morph.js",
)

internal class PresetResultHtmlBuilder(private val asset: (String) -> String) {
    constructor(context: Context) : this({ name ->
        when (name) {
            "windows_gridjs_lib.css" ->
                dev.screengoated.toolbox.mobile.uiassets.ResultAssets.text(
                    dev.screengoated.toolbox.mobile.uiassets.ResultAssets.GRIDJS_CSS,
                    context,
                )
            "windows_gridjs_lib.js" ->
                dev.screengoated.toolbox.mobile.uiassets.ResultAssets.text(
                    dev.screengoated.toolbox.mobile.uiassets.ResultAssets.GRIDJS_JS,
                    context,
                )
            "windows_katex_lib.css" ->
                dev.screengoated.toolbox.mobile.uiassets.ResultAssets.text(
                    dev.screengoated.toolbox.mobile.uiassets.ResultAssets.KATEX_CSS,
                    context,
                )
            "windows_katex_lib.js" ->
                dev.screengoated.toolbox.mobile.uiassets.ResultAssets.text(
                    dev.screengoated.toolbox.mobile.uiassets.ResultAssets.KATEX_JS,
                    context,
                )
            else -> context.assets.open("preset_overlay/$name").bufferedReader().use { it.readText() }
        }
    })

    private val markdownCss by lazy { asset("windows_markdown.css") }
    private val themeCssDark by lazy { asset("windows_markdown_theme_dark.css") }
    private val themeCssLight by lazy { asset("windows_markdown_theme_light.css") }
    private val fitScript by lazy { asset("windows_markdown_fit.js") }
    private val gridCss by lazy { asset("windows_gridjs.css") }
    private val resultDomPatch by lazy { asset("windows_result_dom_patch.js") }
    private val gridInitScript by lazy { asset("windows_gridjs_init.js") }
    private val loadingLib by lazy { M3E_LOADING_LIBRARY_PARTS.joinToString("") { asset(it) } }
    private val loadingInit by lazy { asset("m3e_loading_init.js") }

    fun build(settings: PresetResultHtmlSettings): String {
        val replacements = linkedMapOf(
            "FONT_CSS" to overlayFontCss(),
            "THEME_CSS" to if (settings.isDark) themeCssDark else themeCssLight,
            "WINDOW_CHROME_CSS" to presetResultCss(settings.isDark),
            "MARKDOWN_CSS" to markdownCss,
            "GRIDJS_LIB_CSS" to asset("windows_gridjs_lib.css"),
            "GRIDJS_LIB_JS" to asset("windows_gridjs_lib.js"),
            "KATEX_LIB_CSS" to asset("windows_katex_lib.css"),
            "KATEX_LIB_JS" to asset("windows_katex_lib.js"),
            "RESULT_DOM_PATCH_JS" to resultDomPatch,
            "M3E_LIB_JS" to loadingLib,
            "M3E_INIT_JS" to loadingInit,
            "M3E_IS_DARK" to settings.isDark.toString(),
            "GRIDJS_CSS" to gridCss,
            "GRIDJS_INIT_SCRIPT" to gridInitScript,
            "FIT_SCRIPT" to fitScript,
            "RESULT_JS" to presetResultJavascript(asset),
        )
        return fillOverlayTemplate(presetResultBaseHtmlTemplate(), replacements)
    }
}
