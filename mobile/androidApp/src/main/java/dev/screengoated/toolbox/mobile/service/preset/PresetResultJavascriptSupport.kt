package dev.screengoated.toolbox.mobile.service.preset

import android.content.Context

private const val SELECTION_HELPERS_MARKER = "/*__SGT_SELECTION_HELPERS__*/"

internal fun presetResultJavascript(asset: (String) -> String): String {
    val selectionHelpers = listOf(
        asset("preset_result_selection_overlay.js"),
        asset("preset_result_selection_range.js"),
    ).joinToString("\n")
    val core = asset("preset_result_core.js")
        .replace(SELECTION_HELPERS_MARKER, selectionHelpers)
    return listOf(core, asset("preset_result_touch.js")).joinToString("\n")
}

internal fun presetResultJavascript(context: Context): String = presetResultJavascript { name ->
    context.assets.open("preset_overlay/$name").bufferedReader().use { it.readText() }
}
