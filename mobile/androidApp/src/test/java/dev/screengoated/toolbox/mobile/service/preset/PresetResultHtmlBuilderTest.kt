package dev.screengoated.toolbox.mobile.service.preset

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PresetResultHtmlBuilderTest {
    @Test
    fun everyLoadingLibraryPartIsInlinedAndNoneIsLeftOut() {
        val static = File(repoRoot(), "mobile/androidApp/src/main/preset_overlay_static")
        val shipped = static.list { _, name -> name.startsWith("m3e_loading_indicator_") }!!.toSet()
        assertEquals(upstreamNoticeYears.keys, shipped)
        assertEquals(upstreamNoticeYears.keys, M3E_LOADING_LIBRARY_PARTS.toSet())
    }

    @Test
    fun loadingLibraryPartsKeepTheirUpstreamLicenseNotice() {
        // Each part is one AndroidX graphics-shapes source file (Apache-2.0)
        // and opens with that file's own notice.
        for (name in M3E_LOADING_LIBRARY_PARTS) {
            val source = asset(name)
            val year = upstreamNoticeYears.getValue(name)
            assertTrue("$name: no leading $year licence header", source.startsWith(aospNotice(year)))
            assertEquals("$name: one notice per part", 1, source.split("The Android Open Source Project").size - 1)
        }
    }

    @Test
    fun resultPageInlinesTheLoadingLibraryWholeAndOnce() {
        val html = PresetResultHtmlBuilder(::asset).build(PresetResultHtmlSettings(isDark = true))
        val parts = M3E_LOADING_LIBRARY_PARTS.map(::asset)
        assertEquals(1, html.split(parts.joinToString("")).size - 1)
        // Every part ends its last statement on its own line, so the next
        // part's leading comment cannot swallow or join any code.
        parts.zipWithNext().forEach { (previous, next) ->
            assertTrue(previous.endsWith("}\n") && next.startsWith("/*\n"))
        }
        assertTrue(html.contains("window.RoundedPolygon=RoundedPolygon;window.Morph=Morph;"))
    }

    private val upstreamNoticeYears = mapOf(
        "m3e_loading_indicator_utils.js" to 2022,
        "m3e_loading_indicator_cubic.js" to 2022,
        "m3e_loading_indicator_float_mapping.js" to 2023,
        "m3e_loading_indicator_feature_mapper.js" to 2023,
        "m3e_loading_indicator_measured_polygon.js" to 2023,
        "m3e_loading_indicator_rounded_polygon.js" to 2022,
        "m3e_loading_indicator_morph.js" to 2022,
    )

    private fun aospNotice(year: Int) =
        "/*\n * Copyright $year The Android Open Source Project\n *\n" +
            " * Licensed under the Apache License, Version 2.0 (the \"License\");\n"

    private fun asset(name: String): String {
        val file = File(repoRoot(), "mobile/androidApp/build/generated/presetOverlayAssets/preset_overlay/$name")
        return if (file.isFile) file.readText() else ""
    }

    private fun repoRoot(): File {
        val workingDirectory = requireNotNull(System.getProperty("user.dir"))
        return generateSequence(File(workingDirectory).absoluteFile) { current ->
            current.parentFile
        }.first { root ->
            File(root, "parity-fixtures/preset-system/result-overlay.json").exists()
        }
    }
}
