package dev.screengoated.toolbox.mobile.phonecontrol.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ControlCoreModelsTest {

    @Test
    fun pageTextSeparatesVisibleAndFullWithUnicodeCodePointOffset() {
        val full = "가나다\n보이는 영역\n다음 내용"
        val page = CorePageText.fromVisibleAndFull(
            visible = "보이는 영역",
            full = full,
            total = full.codePointCount(0, full.length),
            truncated = false,
        )
        assertEquals(4, page.visibleOffset)
        assertFalse(page.truncated)

        val encoded = controlCoreJson.encodeToJsonElement(CorePageText.serializer(), page).jsonObject
        assertEquals(
            setOf("visible", "full", "visible_offset", "total", "truncated"),
            encoded.keys,
        )
        assertEquals(4, encoded["visible_offset"]!!.jsonPrimitive.int)
    }

    @Test
    fun viewAndSnapshotMatchRustSerdeFieldNames() {
        val control = CoreControlSummary(
            id = 7,
            kind = "button",
            name = "Save",
            area = CoreArea(10, 20, 100, 40),
            owner = "com.example.app",
            mark = "com.example.app:id/save",
            href = null,
            actionable = true,
            editable = false,
            selected = false,
            isOffscreen = false,
            state = "",
            focused = true,
            x = 500,
            y = 250,
            hasNamesake = true,
        )
        val view = CoreView(
            screen = CoreScreen(CoreArea(0, 0, 1080, 2400), number = 1, count = 1),
            frontId = 12L,
            frontTitle = "Editor",
            jpegB64 = "AAEC",
            notes = "#7 button \"Save\" @500,250",
            glanceB64 = "BAUG",
            snapshot = CoreSnapshot(
                windows = listOf(
                    CoreWindowSummary(
                        handle = 12L,
                        title = "Editor",
                        program = "com.example.app",
                        area = CoreArea(0, 0, 1080, 2400),
                        inFront = true,
                        minimized = false,
                        maximized = false,
                    ),
                ),
                handles = listOf(12L),
                tabs = listOf(CoreTabSummary(title = "Tab 1", selected = true, ownerHandle = 12L)),
                controls = listOf(control),
                url = "https://example.com/doc",
                cursor = listOf(100, 200),
                media = null,
                overlays = null,
            ),
        )
        val json = controlCoreJson.encodeToJsonElement(CoreView.serializer(), view).jsonObject
        assertEquals(
            setOf("screen", "front_id", "front_title", "jpeg_b64", "notes", "glance_b64", "snapshot"),
            json.keys,
        )
        val snap = json["snapshot"]!!.jsonObject
        assertEquals(
            setOf("windows", "handles", "tabs", "controls", "url", "cursor", "media", "overlays"),
            snap.keys,
        )
        val win = snap["windows"]!!.jsonArray[0].jsonObject
        assertEquals(
            setOf("handle", "title", "program", "area", "in_front", "minimized", "maximized"),
            win.keys,
        )
        val tab = snap["tabs"]!!.jsonArray[0].jsonObject
        assertEquals(setOf("title", "selected", "owner_handle"), tab.keys)
        val ctrl = snap["controls"]!!.jsonArray[0].jsonObject
        assertEquals(
            setOf(
                "id", "kind", "name", "area", "owner", "mark", "href",
                "actionable", "editable", "selected", "is_offscreen",
                "state", "focused", "x", "y", "has_namesake",
            ),
            ctrl.keys,
        )
        assertTrue(ctrl["has_namesake"]!!.jsonPrimitive.boolean)
        assertEquals(JsonNull, ctrl["href"])
    }

    @Test
    fun reportAndRejectedTargetMatchRustSerdeFieldNames() {
        val rejected = CoreRejectedTarget(
            fromUrl = "https://example.com/a",
            resolvedName = "Open",
            resolvedKind = "link",
            owner = "com.android.chrome",
            mark = "nav-open",
            area = CoreArea(0, 0, 200, 60),
            modelPoint = listOf(100f, 30f),
            destUrl = "https://example.com/wrong",
            reason = "wrong destination",
        )
        val rejectedJson = controlCoreJson.encodeToJsonElement(
            CoreRejectedTarget.serializer(),
            rejected,
        ).jsonObject
        assertEquals(
            setOf(
                "from_url", "resolved_name", "resolved_kind", "owner",
                "mark", "area", "model_point", "dest_url", "reason",
            ),
            rejectedJson.keys,
        )
        val roundTripped = controlCoreJson.decodeFromJsonElement(
            CoreRejectedTarget.serializer(),
            rejectedJson,
        )
        assertEquals(rejected, roundTripped)

        val report = CoreReport(
            call = "call-1",
            tool = "act",
            answer = buildJsonObject { put("status", "ok") },
            view = null,
            pictures = emptyList(),
            resolvedTargets = listOf(
                CoreResolvedTargetInfo(
                    name = "Submit",
                    kind = "button",
                    owner = "com.example",
                    mark = "btn-submit",
                    href = null,
                    area = CoreArea(10, 20, 80, 40),
                    method = "name",
                    modelPoint = listOf(500f, 400f),
                ),
            ),
            fromUrl = "https://example.com/a",
            toUrl = "https://example.com/b",
            newTab = true,
        )
        val reportJson = controlCoreJson.encodeToJsonElement(CoreReport.serializer(), report).jsonObject
        assertEquals(
            setOf(
                "call", "tool", "answer", "view", "pictures",
                "resolved_targets", "from_url", "to_url", "new_tab",
            ),
            reportJson.keys,
        )
        val rt = reportJson["resolved_targets"]!!.jsonArray[0].jsonObject
        assertEquals(
            setOf("name", "kind", "owner", "mark", "href", "area", "method", "model_point"),
            rt.keys,
        )
        assertTrue(reportJson["new_tab"]!!.jsonPrimitive.boolean)
    }

    @Test
    fun sessionConfigPopulatesCatalogFromGeneratedAndroidSources() {
        val config = ControlCoreSessionConfig.androidDefault(
            apiKey = "test-gemini-key",
            groqApiKey = "test-groq-key",
            hasShell = false,
            shellLabel = "",
        )
        assertEquals("android", config.capabilities.platform)
        assertEquals("test-gemini-key", config.apiKeys["google"])
        assertEquals("test-groq-key", config.apiKeys["groq"])
        assertTrue(config.catalog.liveApiModel.isNotBlank())
        assertTrue(config.catalog.working.isNotEmpty())
        assertTrue(config.catalog.stuck.isNotEmpty())
        assertTrue(config.catalog.thinking.isNotEmpty())
        assertTrue(config.catalog.painting.isNotEmpty())
        assertEquals(CoreModelCatalog.DEFAULT_DECISION_MODEL, config.catalog.decisionModel)
        assertTrue(config.catalog.geminiSearchModel.isNotBlank())

        val json = controlCoreJson.encodeToJsonElement(
            ControlCoreSessionConfig.serializer(),
            config,
        ).jsonObject
        assertEquals(
            setOf(
                "voice",
                "voice_enabled",
                "mic_enabled",
                "max_command_chars",
                "ui_language",
                "verbose_logging",
                "text_diagnostics_enabled",
                "api_keys",
                "capabilities",
                "catalog",
            ),
            json.keys,
        )
        val keysJson = json["api_keys"]!!.jsonObject
        assertEquals("test-gemini-key", keysJson["google"]!!.jsonPrimitive.content)
        assertEquals("test-groq-key", keysJson["groq"]!!.jsonPrimitive.content)

        val catalogJson = json["catalog"]!!.jsonObject
        assertEquals(
            setOf(
                "live_api_model", "live_max_output_tokens", "working", "stuck", "thinking",
                "painting", "decision_model", "groq_search_model", "gemini_search_model",
            ),
            catalogJson.keys,
        )
        val capsJson = json["capabilities"]!!.jsonObject
        assertEquals(
            setOf(
                "platform", "has_shell", "shell_label", "has_multi_window",
                "has_media_transport", "has_local_grounder", "has_overlay",
                "system_prompt_host_notes", "program_tool_notes", "program_vet_notes",
                "user_folders",
            ),
            capsJson.keys,
        )
        assertFalse(capsJson["has_overlay"]!!.jsonPrimitive.boolean)
        assertFalse(capsJson["has_multi_window"]!!.jsonPrimitive.boolean)
        assertEquals("android", capsJson["platform"]!!.jsonPrimitive.contentOrNull)
        assertNull(CorePageText.fromVisibleOnly("").visibleOffset)
        assertTrue(catalogJson["working"] is JsonArray)
        assertEquals("google", catalogJson["working"]!!.jsonArray[0].jsonObject["provider"]!!.jsonPrimitive.content)
    }

    @Test
    fun screenAndAreaGeometryMatchRustMath() {
        val screen = CoreScreen(CoreArea(1920, 0, 1000, 500), number = 2, count = 2)
        assertEquals(2420 to 250, screen.toPixels(500.0, 500.0))
        assertEquals(2919 to 0, screen.toPixels(1200.0, -20.0))
        assertEquals(500 to 500, screen.toModel(2420, 250))

        val a = CoreArea.fromEdges(100, 100, 300, 200)
        val b = CoreArea.fromEdges(200, 100, 400, 200)
        assertEquals(1.0 / 3.0, a.iou(b), 1e-9)
        assertEquals(0.5, a.overlapRatio(b), 1e-9)
        assertTrue(a.contains(100, 100))
        assertFalse(a.contains(300, 200))
    }
}
