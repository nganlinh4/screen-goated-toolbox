package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.preset.GeneratedPresetModelCatalogData
import dev.screengoated.toolbox.mobile.preset.PresetModelProvider
import dev.screengoated.toolbox.mobile.shared.live.GeneratedLiveModelCatalog
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** Shared JSON codec matching Rust `serde_json` defaults across the JNI bridge. */
internal val controlCoreJson: Json = Json {
    encodeDefaults = true
    ignoreUnknownKeys = true
    explicitNulls = true
}

internal fun hostOk(result: JsonElement): ByteArray =
    buildJsonObject {
        put("ok", true)
        put("result", result)
    }.toString().toByteArray(Charsets.UTF_8)

internal fun hostErr(message: String): ByteArray =
    buildJsonObject {
        put("ok", false)
        put("error", message.ifBlank { "host_error" })
    }.toString().toByteArray(Charsets.UTF_8)

/** Mirror of `native/control_core/src/types/geometry.rs::Area`. */
@Serializable
internal data class CoreArea(
    val left: Int = 0,
    val top: Int = 0,
    val width: Int = 0,
    val height: Int = 0,
) {
    fun right(): Int = left + width
    fun bottom(): Int = top + height
    fun center(): Pair<Int, Int> = (left + width / 2) to (top + height / 2)
    fun isEmpty(): Boolean = width <= 0 || height <= 0
    fun pixelArea(): Long = max(0, width).toLong() * max(0, height).toLong()

    fun contains(x: Int, y: Int): Boolean = x in left until right() && y in top until bottom()

    fun clippedTo(other: CoreArea): CoreArea {
        val l = max(left, other.left)
        val t = max(top, other.top)
        val r = min(right(), other.right())
        val b = min(bottom(), other.bottom())
        return CoreArea(left = l, top = t, width = r - l, height = b - t)
    }

    fun iou(other: CoreArea): Double {
        val inter = clippedTo(other).pixelArea().toDouble()
        if (inter <= 0.0) return 0.0
        val union = pixelArea().toDouble() + other.pixelArea().toDouble() - inter
        return if (union <= 0.0) 0.0 else inter / union
    }

    fun overlapRatio(other: CoreArea): Double {
        val inter = clippedTo(other).pixelArea().toDouble()
        val denom = min(pixelArea(), other.pixelArea()).toDouble()
        return if (inter <= 0.0 || denom <= 0.0) 0.0 else inter / denom
    }

    companion object {
        fun fromEdges(left: Int, top: Int, right: Int, bottom: Int): CoreArea =
            CoreArea(left = left, top = top, width = right - left, height = bottom - top)
    }
}

/** Mirror of `native/control_core/src/types/geometry.rs::Screen`. */
@Serializable
internal data class CoreScreen(
    val area: CoreArea = CoreArea(),
    val number: Int = 1,
    val count: Int = 1,
) {
    fun toPixels(x: Double, y: Double): Pair<Int, Int> {
        fun along(value: Double, start: Int, size: Int): Int {
            val safe = max(1, size)
            val offset = (value.coerceIn(0.0, 1000.0) / 1000.0 * safe).roundToInt()
            return start + min(offset, safe - 1)
        }
        return along(x, area.left, area.width) to along(y, area.top, area.height)
    }

    fun toModel(x: Int, y: Int): Pair<Int, Int> {
        fun along(value: Int, start: Int, size: Int): Int =
            ((value - start).toDouble() / max(1, size).toDouble() * 1000.0).roundToInt()
        return along(x, area.left, area.width) to along(y, area.top, area.height)
    }

    companion object {
        const val GLANCE_WIDTH: Int = 128
        const val GLANCE_HEIGHT: Int = 72
        const val UNSEEN: Byte = 0xFF.toByte()
    }
}

/** Mirror of `native/control_core/src/types/mod.rs::Control`. */
@Serializable
internal data class CoreControl(
    val name: String = "",
    val kind: String = "",
    val rank: Int = 0,
    val area: CoreArea = CoreArea(),
    val enabled: Boolean = true,
    val password: Boolean = false,
    val focused: Boolean = false,
    val state: String = "",
    val actionable: Boolean = false,
    val editable: Boolean = false,
    val selected: Boolean = false,
    @SerialName("is_offscreen")
    val isOffscreen: Boolean = false,
    val mark: String? = null,
    val href: String? = null,
    val owner: String? = null,
)

/** Mirror of `native/control_core/src/types/mod.rs::ControlSummary`. */
@Serializable
internal data class CoreControlSummary(
    val id: Int = 0,
    val kind: String = "",
    val name: String = "",
    val area: CoreArea = CoreArea(),
    val owner: String? = null,
    val mark: String? = null,
    val href: String? = null,
    val actionable: Boolean = false,
    val editable: Boolean = false,
    val selected: Boolean = false,
    @SerialName("is_offscreen")
    val isOffscreen: Boolean = false,
    val state: String = "",
    val focused: Boolean = false,
    val x: Int = 0,
    val y: Int = 0,
    @SerialName("has_namesake")
    val hasNamesake: Boolean = false,
)

/** Mirror of `native/control_core/src/types/mod.rs::WindowSummary`. */
@Serializable
internal data class CoreWindowSummary(
    val handle: Long = 0L,
    val title: String = "",
    val program: String = "",
    val area: CoreArea? = null,
    @SerialName("in_front")
    val inFront: Boolean = false,
    val minimized: Boolean = false,
    val maximized: Boolean = false,
)

/** Mirror of `native/control_core/src/types/mod.rs::TabSummary`. */
@Serializable
internal data class CoreTabSummary(
    val title: String = "",
    val selected: Boolean = false,
    @SerialName("owner_handle")
    val ownerHandle: Long = 0L,
)

/** Mirror of `native/control_core/src/types/mod.rs::Snapshot`. */
@Serializable
internal data class CoreSnapshot(
    val windows: List<CoreWindowSummary> = emptyList(),
    val handles: List<Long> = emptyList(),
    val tabs: List<CoreTabSummary> = emptyList(),
    val controls: List<CoreControlSummary> = emptyList(),
    val url: String? = null,
    val cursor: List<Int>? = null,
    val media: String? = null,
    val overlays: String? = null,
)

/**
 * Mirror of `native/control_core/src/types/page_text.rs::PageText`.
 *
 * Preserves explicit separation between text currently visible inside the
 * viewport and full loaded document text (which may include off-screen DOM).
 */
@Serializable
internal data class CorePageText(
    val visible: String = "",
    val full: String = "",
    @SerialName("visible_offset")
    val visibleOffset: Int? = null,
    val total: Int = 0,
    val truncated: Boolean = false,
) {
    companion object {
        fun fromVisibleOnly(visible: String, truncated: Boolean = false): CorePageText {
            val totalChars = visible.codePointCount(0, visible.length)
            return CorePageText(
                visible = visible,
                full = visible,
                visibleOffset = if (visible.isNotEmpty()) 0 else null,
                total = totalChars,
                truncated = truncated,
            )
        }

        fun fromVisibleAndFull(
            visible: String,
            full: String,
            total: Int,
            truncated: Boolean,
        ): CorePageText {
            val fullChars = full.codePointCount(0, full.length)
            val effectiveTotal = max(total, fullChars)
            val offset = locateCodePointOffset(full, visible)
            return CorePageText(
                visible = visible,
                full = full,
                visibleOffset = offset,
                total = effectiveTotal,
                truncated = truncated || effectiveTotal > fullChars,
            )
        }

        private fun locateCodePointOffset(full: String, visible: String): Int? {
            if (full.isEmpty() || visible.isBlank()) return null
            val exact = full.indexOf(visible)
            if (exact >= 0) return full.codePointCount(0, exact)
            val trimmed = visible.trim()
            val trimIndex = full.indexOf(trimmed)
            return if (trimIndex >= 0) full.codePointCount(0, trimIndex) else null
        }
    }
}

/** Wire representation of `native/control_core/src/types/mod.rs::View`. */
@Serializable
internal data class CoreView(
    val screen: CoreScreen = CoreScreen(),
    @SerialName("front_id")
    val frontId: Long = 0L,
    @SerialName("front_title")
    val frontTitle: String = "",
    @SerialName("jpeg_b64")
    val jpegB64: String = "",
    val notes: String = "",
    @SerialName("glance_b64")
    val glanceB64: String = "",
    val snapshot: CoreSnapshot = CoreSnapshot(),
)

/** Wire representation of `native/control_core/src/types/mod.rs::Picture`. */
@Serializable
internal data class CorePicture(
    val label: String,
    @SerialName("jpeg_b64")
    val jpegB64: String,
)

/** Mirror of `native/control_core/src/types/mod.rs::Passage`. */
@Serializable
internal data class CorePassage(
    val query: String? = null,
    val from: Int = 0,
)

/** Mirror of `native/control_core/src/types/work.rs::ResolvedTargetInfo`. */
@Serializable
internal data class CoreResolvedTargetInfo(
    val name: String = "",
    val kind: String = "",
    val owner: String? = null,
    val mark: String? = null,
    val href: String? = null,
    val area: CoreArea? = null,
    val method: String = "",
    @SerialName("model_point")
    val modelPoint: List<Float>? = null,
)

/** Mirror of `native/control_core/src/types/work.rs::RejectedTarget`. */
@Serializable
internal data class CoreRejectedTarget(
    @SerialName("from_url")
    val fromUrl: String? = null,
    @SerialName("resolved_name")
    val resolvedName: String = "",
    @SerialName("resolved_kind")
    val resolvedKind: String = "",
    val owner: String? = null,
    val mark: String? = null,
    val area: CoreArea? = null,
    @SerialName("model_point")
    val modelPoint: List<Float>? = null,
    @SerialName("dest_url")
    val destUrl: String? = null,
    val reason: String = "",
)

/** Mirror of `native/control_core/src/types/work.rs::StepResult`. */
@Serializable
internal data class CoreStepResult(
    val index: Int = 0,
    val action: String = "",
    val target: String = "",
    val note: String? = null,
    val ok: Boolean = false,
    val resolved: CoreResolvedTargetInfo? = null,
)

/** Wire representation of `native/control_core/src/types/work.rs::Report`. */
@Serializable
internal data class CoreReport(
    val call: String = "",
    val tool: String = "",
    val answer: JsonElement = JsonNull,
    val view: CoreView? = null,
    val pictures: List<CorePicture> = emptyList(),
    @SerialName("resolved_targets")
    val resolvedTargets: List<CoreResolvedTargetInfo> = emptyList(),
    @SerialName("from_url")
    val fromUrl: String? = null,
    @SerialName("to_url")
    val toUrl: String? = null,
    @SerialName("new_tab")
    val newTab: Boolean = false,
)

/** Mirror of `native/control_core/src/types/work.rs::HostCapabilities`. */
@Serializable
internal data class CoreHostCapabilities(
    val platform: String = "android",
    @SerialName("has_shell")
    val hasShell: Boolean = false,
    @SerialName("shell_label")
    val shellLabel: String = "",
    @SerialName("has_multi_window")
    val hasMultiWindow: Boolean = false,
    @SerialName("has_media_transport")
    val hasMediaTransport: Boolean = true,
    @SerialName("has_local_grounder")
    val hasLocalGrounder: Boolean = false,
    @SerialName("has_overlay")
    val hasOverlay: Boolean = true,
    @SerialName("system_prompt_host_notes")
    val systemPromptHostNotes: String = "",
    @SerialName("program_tool_notes")
    val programToolNotes: String = "",
    @SerialName("program_vet_notes")
    val programVetNotes: String = "",
    @SerialName("user_folders")
    val userFolders: List<List<String>> = emptyList(),
)

/** Mirror of `native/control_core/src/types/work.rs::ModelSpec`. */
@Serializable
internal data class CoreModelSpec(
    val id: String,
    @SerialName("api_name")
    val apiName: String,
    val provider: String,
)

/** Mirror of `native/control_core/src/types/work.rs::ModelCatalog`. */
@Serializable
internal data class CoreModelCatalog(
    @SerialName("live_api_model")
    val liveApiModel: String,
    @SerialName("live_max_output_tokens")
    val liveMaxOutputTokens: Int? = null,
    val working: List<CoreModelSpec> = emptyList(),
    val stuck: List<CoreModelSpec> = emptyList(),
    val thinking: List<CoreModelSpec> = emptyList(),
    val painting: List<CoreModelSpec> = emptyList(),
    @SerialName("decision_model")
    val decisionModel: String = DEFAULT_DECISION_MODEL,
    @SerialName("groq_search_model")
    val groqSearchModel: String? = null,
    @SerialName("gemini_search_model")
    val geminiSearchModel: String = DEFAULT_GEMINI_SEARCH_MODEL,
) {
    companion object {
        const val DEFAULT_DECISION_MODEL: String = "gemini-decision-2"
        const val DEFAULT_GEMINI_SEARCH_MODEL: String = "gemini-robotics-er-2-preview"
        const val DEFAULT_GROQ_SEARCH_MODEL: String = "openai/gpt-oss-120b"

        fun fromGeneratedCatalog(): CoreModelCatalog {
            val byId = GeneratedPresetModelCatalogData.models.associateBy { it.id }
            fun mapChain(ids: List<String>): List<CoreModelSpec> = ids.mapNotNull { id ->
                val descriptor = byId[id] ?: return@mapNotNull null
                CoreModelSpec(
                    id = descriptor.id,
                    apiName = descriptor.fullName,
                    provider = descriptor.provider.toCoreProvider(),
                )
            }
            val searchApiModel = GeneratedPresetModelCatalogData
                .apiModelName("google-gemini-robotics-er-2-text")
                ?: DEFAULT_GEMINI_SEARCH_MODEL
            val groqSearchApiModel = GeneratedPresetModelCatalogData
                .apiModelName("groq-gpt-oss-120b-text")
            val liveModel = GeneratedLiveModelCatalog.PHONE_CONTROL_LIVE_API_MODEL
            val liveMaxOutputTokens = GeneratedLiveModelCatalog.endpointProfile(liveModel)
                ?.maxOutputTokens
                ?.toInt()
            return CoreModelCatalog(
                liveApiModel = liveModel,
                liveMaxOutputTokens = liveMaxOutputTokens,
                working = mapChain(GeneratedPresetModelCatalogData.controlWorkingModelChain),
                stuck = mapChain(GeneratedPresetModelCatalogData.controlStuckModelChain),
                thinking = mapChain(GeneratedPresetModelCatalogData.controlThinkingModelChain),
                painting = mapChain(GeneratedPresetModelCatalogData.controlPaintingModelChain),
                decisionModel = DEFAULT_DECISION_MODEL,
                groqSearchModel = groqSearchApiModel,
                geminiSearchModel = searchApiModel,
            )
        }
    }
}

private fun PresetModelProvider.toCoreProvider(): String = when (this) {
    PresetModelProvider.GOOGLE,
    PresetModelProvider.GEMINI_LIVE,
    -> "google"
    PresetModelProvider.GROQ -> "groq"
    PresetModelProvider.OPENROUTER -> "openrouter"
    PresetModelProvider.NVIDIA -> "nvidia"
    PresetModelProvider.GOOGLE_GTX -> "google_gtx"
    PresetModelProvider.OLLAMA -> "ollama"
    PresetModelProvider.QRSERVER -> "qrserver"
    PresetModelProvider.TAALAS -> "taalas"
}

/** Session startup configuration matching `native/control_core/src/jni_bridge/protocol.rs::SessionConfig`. */
@Serializable
internal data class ControlCoreSessionConfig(
    val voice: String = "Aoede",
    @SerialName("voice_enabled")
    val voiceEnabled: Boolean = true,
    @SerialName("mic_enabled")
    val micEnabled: Boolean = true,
    @SerialName("max_command_chars")
    val maxCommandChars: Int = DEFAULT_MAX_COMMAND_CHARS,
    @SerialName("ui_language")
    val uiLanguage: String = "en",
    @SerialName("verbose_logging")
    val verboseLogging: Boolean = false,
    @SerialName("text_diagnostics_enabled")
    val textDiagnosticsEnabled: Boolean = false,
    @SerialName("api_keys")
    val apiKeys: Map<String, String> = emptyMap(),
    val capabilities: CoreHostCapabilities = CoreHostCapabilities(),
    val catalog: CoreModelCatalog = CoreModelCatalog(liveApiModel = ""),
) {
    companion object {
        const val DEFAULT_MAX_COMMAND_CHARS: Int = 4_000

        fun androidDefault(
            apiKey: String,
            groqApiKey: String = "",
            hasShell: Boolean = false,
            shellLabel: String = "",
            voiceOn: Boolean = true,
            earOn: Boolean = true,
            verboseLogging: Boolean = false,
            textDiagnosticsEnabled: Boolean = false,
            maxCommandChars: Int = DEFAULT_MAX_COMMAND_CHARS,
            voiceName: String = "Aoede",
            uiLanguage: String = "en",
            userFolders: List<List<String>> = emptyList(),
        ): ControlCoreSessionConfig {
            val shellUser = when (shellLabel.trim().lowercase()) {
                "root" -> "root (UID 0)"
                "sgt_adb", "shizuku", "shizuku_shell" -> "shell (UID 2000)"
                "" -> "none"
                else -> shellLabel.trim()
            }
            val programNotes = if (hasShell) {
                "Shell commands run via /system/bin/sh -c as $shellUser in /data/local/tmp " +
                    "(provider: $shellLabel, default timeout 60s, max 120s). Return values come " +
                    "from real process stdout, stderr, and exit_code."
            } else {
                "Shell execution is unavailable on standard authority and requires SGT Bridge, " +
                    "Shizuku, or root."
            }
            val programVetNotes = if (hasShell) {
                "This Android /system/bin/sh command is about to run as $shellUser in " +
                    "/data/local/tmp (provider: $shellLabel, timeout 60s). Print only facts needed " +
                    "for the user's goal and never delete or overwrite unrelated files:"
            } else {
                "Shell execution is unavailable on standard Android authority."
            }
            val hostNotes = buildString {
                append("Operating on an Android device. ")
                append("UI actions use Accessibility nodes and touch gestures (tap, double_click, long press, swipe, move_path, scroll, keep_scrolling, type, press) with elevated input fallback when selected. ")
                append("Hover pointers, freeform screen overlays, and multi-window arrangement are unavailable on Android. ")
                append("System navigation keys supported via press: back (nav_back), home (nav_home), recents, notifications, and quick_settings. ")
                append("Implemented system requests (pass request plus required structured fields): capabilities, storage, audio, process, clipboard, clipboard_set (text), list_files (path; optional kind, extensions, sort_by, descending, limit), exact_edit (path, expected_sha256, replacements[{old_text, new_text, expected_count}]), save_artifact (artifact_id, path; optional overwrite), read_artifact (artifact_id), browser_history (direction: back|forward), browser_eval (code), browser_dialog (accept; optional prompt_text), browser_upload (selector, path), browser_wait_for (selector; optional timeout_ms), list_apps, launch_app (name or package), volume_get, volume_set (value), volume_up, volume_down, mute, unmute, settings (section or target: wifi, bluetooth, display, sound, battery, accessibility, apps), and datetime. ")
                append("Playback actions: status, play, pause, toggle, next, previous, stop, volume_up, volume_down, mute, and set_volume. ")
                append("Screen reads separate viewport-visible Accessibility text from off-screen CDP document text.")
            }
            val keys = buildMap {
                val googleKey = apiKey.trim()
                if (googleKey.isNotEmpty()) put("google", googleKey)
                val groqKey = groqApiKey.trim()
                if (groqKey.isNotEmpty()) put("groq", groqKey)
            }
            return ControlCoreSessionConfig(
                voice = voiceName.ifBlank { "Aoede" },
                voiceEnabled = voiceOn,
                micEnabled = earOn,
                maxCommandChars = maxCommandChars.coerceAtLeast(256),
                uiLanguage = uiLanguage.ifBlank { "en" },
                verboseLogging = verboseLogging,
                textDiagnosticsEnabled = textDiagnosticsEnabled,
                apiKeys = keys,
                capabilities = CoreHostCapabilities(
                    platform = "android",
                    hasShell = hasShell,
                    shellLabel = shellLabel,
                    hasMultiWindow = false,
                    hasMediaTransport = true,
                    hasLocalGrounder = true,
                    hasOverlay = false,
                    systemPromptHostNotes = hostNotes,
                    programToolNotes = programNotes,
                    programVetNotes = programVetNotes,
                    userFolders = userFolders,
                ),
                catalog = CoreModelCatalog.fromGeneratedCatalog(),
            )
        }
    }
}
