package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityObservation
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityWindowSnapshot
import java.net.URI
import java.util.Base64
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/**
 * Handles `eyes.*` host calls from the Rust Control core.
 *
 * Password text is never exposed in control summaries, notes, or page text, and
 * `eyes.page_text` strictly separates viewport-visible Accessibility text from
 * off-screen CDP document text.
 */
internal class AndroidHostEyes(
    private val platform: EyesPlatform,
    private val visualEvidenceEnabled: () -> Boolean = { true },
) {
    private val lastCapturedScreen = AtomicReference<CoreScreen?>(null)
    private val lastVisualRevision = AtomicReference<Long?>(null)

    fun activeScreen(): CoreScreen = platform.activeScreen()

    fun lastScreen(): CoreScreen? = lastCapturedScreen.get()

    fun lastVisualRevision(): Long? = lastVisualRevision.get()

    suspend fun captureGlance(): ByteArray? {
        if (!visualEvidenceEnabled()) return null
        val frame = platform.captureCleanFrame() ?: return null
        lastCapturedScreen.set(frame.screen)
        frame.visualRevision?.let(lastVisualRevision::set)
        return frame.glanceBytes
    }
    fun handleCall(op: String, request: JsonObject): JsonElement = runBlocking {
        when (op) {
            "eyes.screen_in_use" -> controlCoreJson.encodeToJsonElement(
                CoreScreen.serializer(),
                platform.activeScreen(),
            )
            "eyes.look" -> {
                check(visualEvidenceEnabled()) { "Visual evidence is suspended during protected checkpoint" }
                controlCoreJson.encodeToJsonElement(CoreView.serializer(), look())
            }
            "eyes.glance" -> {
                val screen = platform.activeScreen()
                val glance = if (visualEvidenceEnabled()) {
                    platform.captureCleanFrame()?.glanceBytes
                } else {
                    null
                } ?: ByteArray(CoreScreen.GLANCE_WIDTH * CoreScreen.GLANCE_HEIGHT)
                buildJsonObject {
                    put("screen", controlCoreJson.encodeToJsonElement(CoreScreen.serializer(), screen))
                    put("bytes_b64", Base64.getEncoder().encodeToString(glance))
                }
            }
            "eyes.picture" -> {
                check(visualEvidenceEnabled()) { "Visual evidence is suspended during protected checkpoint" }
                picture(request)
            }
            "eyes.page_text" -> controlCoreJson.encodeToJsonElement(
                CorePageText.serializer(),
                if (visualEvidenceEnabled()) pageText() else CorePageText(),
            )
            "eyes.read_page" -> {
                if (!visualEvidenceEnabled()) {
                    controlCoreJson.encodeToJsonElement(CorePageText.serializer(), CorePageText())
                } else {
                    readPage(request)
                }
            }
            "eyes.zoom" -> {
                check(visualEvidenceEnabled()) { "Visual evidence is suspended during protected checkpoint" }
                zoom(request)
            }
            "eyes.find_targets" -> {
                if (!visualEvidenceEnabled()) {
                    val hasQuery = !(request.stringField("query") ?: request.stringField("name")).isNullOrBlank()
                    if (hasQuery) JsonObject(emptyMap()) else JsonArray(emptyList())
                } else {
                    findTargets(request)
                }
            }
            "eyes.wait_for_rest" -> waitForRest(request)
            else -> throw IllegalArgumentException("Unsupported eyes op: $op")
        }
    }

    suspend fun look(requestedScreen: Int? = null): CoreView {
        val frame = platform.captureCleanFrame()
        if (frame != null) {
            lastCapturedScreen.set(frame.screen)
            frame.visualRevision?.let(lastVisualRevision::set)
        }
        val rawScreen = frame?.screen ?: platform.activeScreen()
        val screen = if (requestedScreen != null && requestedScreen != rawScreen.number) {
            platform.activeScreen()
        } else {
            rawScreen
        }
        val obs = platform.observeAccessibility()
        val windows = obs?.windows?.filter { !it.controllerOwned }.orEmpty()
        val front = selectFrontWindow(windows)
        val controls = obs?.let { buildControlSummaries(it, screen, front?.id?.toLong()) }.orEmpty()
        val tabs = platform.cdpTabs()
        val cdpUrl = platform.readCdpPage()?.url
        val url = cdpUrl ?: obs?.let { extractVisibleUrl(it, front?.id?.toLong()) }
        val windowSummaries = windows.map { w ->
            CoreWindowSummary(
                handle = w.id.toLong(),
                title = w.title.orEmpty().ifBlank { w.packageName.orEmpty() },
                program = w.packageName.orEmpty(),
                area = CoreArea.fromEdges(w.bounds.left, w.bounds.top, w.bounds.right, w.bounds.bottom),
                inFront = w.id == front?.id,
                minimized = false,
                maximized = false,
            )
        }
        val media = platform.mediaSummary()
        val snapshot = CoreSnapshot(
            windows = windowSummaries,
            handles = windowSummaries.map(CoreWindowSummary::handle),
            tabs = tabs,
            controls = controls,
            url = url,
            cursor = null,
            media = media,
            overlays = null,
        )
        val frontTitle = front?.title?.takeIf(String::isNotBlank)
            ?: front?.packageName.orEmpty()
        val notes = formatScreenNotes(frontTitle, url, windowSummaries, controls, media)
        val jpegB64 = frame?.jpegBytes?.let { Base64.getEncoder().encodeToString(it) }.orEmpty()
        val glanceB64 = frame?.glanceBytes?.let { Base64.getEncoder().encodeToString(it) }.orEmpty()
        return CoreView(
            screen = screen,
            frontId = front?.id?.toLong() ?: 0L,
            frontTitle = frontTitle,
            jpegB64 = jpegB64,
            notes = notes,
            glanceB64 = glanceB64,
            snapshot = snapshot,
        )
    }

    suspend fun pageText(): CorePageText {
        val obs = platform.observeAccessibility()
        val front = obs?.windows?.filter { !it.controllerOwned }?.let(::selectFrontWindow)
        val visible = obs?.let { extractVisibleViewportText(it, front?.id?.toLong()) }.orEmpty()
        val cdp = platform.readCdpPage()
        return if (cdp != null && cdp.fullText.isNotEmpty()) {
            CorePageText.fromVisibleAndFull(
                visible = visible,
                full = cdp.fullText,
                total = cdp.fullText.codePointCount(0, cdp.fullText.length),
                truncated = cdp.truncated,
            )
        } else {
            CorePageText.fromVisibleOnly(visible = visible, truncated = obs?.truncated == true)
        }
    }

    private suspend fun picture(request: JsonObject): JsonElement {
        val screen = platform.activeScreen()
        val areaBox = parseNormBox(request["area"])
        val bytes = if (areaBox != null) {
            platform.cropFrame(screen, areaBox)
        } else {
            platform.captureCleanFrame()?.jpegBytes
        } ?: ByteArray(0)
        return buildJsonObject {
            put("screen", controlCoreJson.encodeToJsonElement(CoreScreen.serializer(), screen))
            put("jpeg_b64", Base64.getEncoder().encodeToString(bytes))
        }
    }

    private suspend fun readPage(request: JsonObject): JsonElement {
        val query = request.stringField("query")?.takeIf(String::isNotBlank)
        val from = (request.intField("from") ?: 0).coerceAtLeast(0)
        val maxChars = (request.intField("max_chars") ?: DEFAULT_READ_CHARS).coerceIn(100, MAX_READ_CHARS)
        val page = pageText()
        val sliced = if (from > 0) {
            val source = page.full.ifEmpty { page.visible }
            val startIdx = offsetToUtf16(source, from)
            val rest = if (startIdx < source.length) source.substring(startIdx) else ""
            val bounded = takeCodePoints(rest, maxChars)
            val remaining = source.codePointCount(0, source.length) > from + bounded.codePointCount(0, bounded.length)
            CorePageText(
                visible = "",
                full = bounded,
                visibleOffset = null,
                total = source.codePointCount(0, source.length),
                truncated = remaining || page.truncated,
            )
        } else if (query != null) {
            val source = page.full.ifEmpty { page.visible }
            val matching = filterLinesByQuery(source, query)
            val bounded = takeCodePoints(matching, maxChars)
            CorePageText(
                visible = takeCodePoints(filterLinesByQuery(page.visible, query), maxChars),
                full = bounded,
                visibleOffset = null,
                total = matching.codePointCount(0, matching.length),
                truncated = matching.length > bounded.length || page.truncated,
            )
        } else {
            page
        }
        return controlCoreJson.encodeToJsonElement(CorePageText.serializer(), sliced)
    }

    private suspend fun zoom(request: JsonObject): JsonElement {
        val screen = lastCapturedScreen.get() ?: platform.activeScreen()
        val box = parseNormBox(request["box_norm"].nonNullOrNull() ?: request["area"].nonNullOrNull()) ?: run {
            val px = request.doubleField("x") ?: (screen.area.width / 2.0)
            val py = request.doubleField("y") ?: (screen.area.height / 2.0)
            val w = request.doubleField("width") ?: (screen.area.width * 0.35)
            val h = request.doubleField("height") ?: (screen.area.height * 0.35)
            val sw = max(1.0, screen.area.width.toDouble())
            val sh = max(1.0, screen.area.height.toDouble())
            doubleArrayOf(
                ((px - w / 2.0 - screen.area.left) / sw * 1000.0).coerceIn(0.0, 1000.0),
                ((py - h / 2.0 - screen.area.top) / sh * 1000.0).coerceIn(0.0, 1000.0),
                ((px + w / 2.0 - screen.area.left) / sw * 1000.0).coerceIn(0.0, 1000.0),
                ((py + h / 2.0 - screen.area.top) / sh * 1000.0).coerceIn(0.0, 1000.0),
            )
        }
        val bytes = platform.cropFrame(screen, box) ?: ByteArray(0)
        val area = CoreArea.fromEdges(
            screen.area.left + (box[0] / 1000.0 * screen.area.width).toInt(),
            screen.area.top + (box[1] / 1000.0 * screen.area.height).toInt(),
            screen.area.left + (box[2] / 1000.0 * screen.area.width).toInt(),
            screen.area.top + (box[3] / 1000.0 * screen.area.height).toInt(),
        )
        return buildJsonObject {
            put("area", controlCoreJson.encodeToJsonElement(CoreArea.serializer(), area))
            put("jpeg_b64", Base64.getEncoder().encodeToString(bytes))
        }
    }

    private suspend fun findTargets(request: JsonObject): JsonElement {
        val query = (request.stringField("query") ?: request.stringField("name")).orEmpty().trim()
        val useGrounder = (request["use_grounder"] as? JsonPrimitive)?.booleanOrNull ?: true
        val screen = platform.activeScreen()
        val obs = platform.observeAccessibility()
        val front = obs?.windows?.filter { !it.controllerOwned }?.let(::selectFrontWindow)
        // Without a query, Rust `JniHostEyes::controls` expects a JSON array of `CoreControl`.
        if (query.isEmpty()) {
            val controls = obs?.let { buildControls(it, front?.id?.toLong()) }.orEmpty()
            return buildJsonArray {
                controls.forEach { control ->
                    add(controlCoreJson.encodeToJsonElement(CoreControl.serializer(), control))
                }
            }
        }
        val summaries = obs?.let { buildControlSummaries(it, screen, front?.id?.toLong()) }.orEmpty()
        val rejected = parseRejectedTargets(request["rejected_targets"])
        val currentUrl = platform.readCdpPage()?.url ?: obs?.let { extractVisibleUrl(it, front?.id?.toLong()) }
        val normalized = query.lowercase()
        val matches = summaries.filter { summary ->
            val textMatch = summary.name.lowercase().contains(normalized) ||
                summary.kind.lowercase().contains(normalized)
            textMatch && !isSummaryRejected(currentUrl, summary, rejected)
        }
        val grounded = if (matches.isEmpty() && useGrounder) {
            platform.groundTarget(query, request.stringField("context").orEmpty())
        } else {
            null
        }
        val topArea = matches.firstOrNull()?.area ?: grounded?.area
        return buildJsonObject {
            if (topArea != null) {
                put("area", controlCoreJson.encodeToJsonElement(CoreArea.serializer(), topArea))
            }
            put("matches", buildJsonArray {
                matches.forEach { summary ->
                    add(controlCoreJson.encodeToJsonElement(CoreControlSummary.serializer(), summary))
                }
            })
            if (grounded != null) {
                put("grounded", buildJsonObject {
                    put("name", grounded.name)
                    put("area", controlCoreJson.encodeToJsonElement(CoreArea.serializer(), grounded.area))
                    put("model_point", buildJsonArray {
                        add(JsonPrimitive(grounded.modelPoint.first))
                        add(JsonPrimitive(grounded.modelPoint.second))
                    })
                    put("method", "grounder")
                })
            }
        }
    }

    internal fun buildControls(
        obs: AccessibilityObservation,
        frontWindowId: Long?,
    ): List<CoreControl> = obs.elements.filter { el ->
        el.visible && !el.controllerOwned && (frontWindowId == null || el.target.windowId == frontWindowId)
    }.mapIndexed { index, el ->
        val name = if (el.isProtected) {
            ""
        } else {
            listOfNotNull(el.label, el.value, el.hint)
                .firstOrNull(String::isNotBlank)
                .orEmpty()
                .replace(WHITESPACE, " ")
                .trim()
        }
        val state = if (el.isProtected) {
            "protected"
        } else {
            buildList {
                el.stateDescription?.takeIf(String::isNotBlank)?.let(::add)
                if (!el.enabled) add("disabled")
                el.checked?.let { add(if (it) "checked" else "unchecked") }
            }.joinToString(", ")
        }
        CoreControl(
            name = name,
            kind = el.role,
            rank = index,
            area = CoreArea.fromEdges(el.bounds.left, el.bounds.top, el.bounds.right, el.bounds.bottom),
            enabled = el.enabled,
            password = el.isProtected,
            focused = el.focused,
            state = state,
            actionable = el.actions.isNotEmpty() || el.role == "button" || el.role == "checkbox" || el.role == "switch",
            editable = el.role == "text_field" || "fill" in el.actions,
            selected = el.selected,
            isOffscreen = false,
            mark = el.viewId?.takeIf(String::isNotBlank),
            href = null,
            owner = el.packageName.takeIf(String::isNotBlank),
        )
    }

    private suspend fun waitForRest(request: JsonObject): JsonElement {
        val timeoutMs = (request.longField("timeout_ms") ?: DEFAULT_SETTLE_TIMEOUT_MS).coerceIn(100L, 10_000L)
        val started = System.currentTimeMillis()
        var previous: ByteArray? = platform.captureCleanFrame()?.glanceBytes
        while (System.currentTimeMillis() - started < timeoutMs) {
            delay(SETTLE_POLL_MS)
            val current = platform.captureCleanFrame()?.glanceBytes ?: continue
            val prev = previous
            if (prev != null && glanceDiff(prev, current) <= SETTLE_MEAN_DIFF_THRESHOLD) {
                return buildJsonObject {
                    put("settled", true)
                    put("elapsed_ms", System.currentTimeMillis() - started)
                    put("glance_b64", Base64.getEncoder().encodeToString(current))
                }
            }
            previous = current
        }
        return buildJsonObject {
            put("settled", false)
            put("elapsed_ms", System.currentTimeMillis() - started)
            previous?.let { put("glance_b64", Base64.getEncoder().encodeToString(it)) }
        }
    }

    internal fun buildControlSummaries(
        obs: AccessibilityObservation,
        screen: CoreScreen,
        frontWindowId: Long?,
    ): List<CoreControlSummary> {
        val raw = obs.elements.filter { el ->
            el.visible && !el.controllerOwned && (frontWindowId == null || el.target.windowId == frontWindowId)
        }.map { el ->
            // Strict password redaction: never expose any text from protected fields.
            val name = if (el.isProtected) {
                ""
            } else {
                listOfNotNull(el.label, el.value, el.hint)
                    .firstOrNull(String::isNotBlank)
                    .orEmpty()
                    .replace(WHITESPACE, " ")
                    .trim()
            }
            val state = if (el.isProtected) {
                "protected"
            } else {
                buildList {
                    el.stateDescription?.takeIf(String::isNotBlank)?.let(::add)
                    if (!el.enabled) add("disabled")
                    el.checked?.let { add(if (it) "checked" else "unchecked") }
                }.joinToString(", ")
            }
            val area = CoreArea.fromEdges(el.bounds.left, el.bounds.top, el.bounds.right, el.bounds.bottom)
            val (cx, cy) = area.center()
            val (mx, my) = screen.toModel(cx, cy)
            CoreControlSummary(
                id = el.id,
                kind = el.role,
                name = name,
                area = area,
                owner = el.packageName.takeIf(String::isNotBlank),
                mark = el.viewId?.takeIf(String::isNotBlank),
                href = null,
                actionable = el.actions.isNotEmpty() || el.role == "button" || el.role == "checkbox" || el.role == "switch",
                editable = el.role == "text_field" || "fill" in el.actions,
                selected = el.selected,
                isOffscreen = false,
                state = state,
                focused = el.focused,
                x = mx.coerceIn(0, 1000),
                y = my.coerceIn(0, 1000),
                hasNamesake = false,
            )
        }
        val counts = raw.filter { it.name.isNotBlank() }
            .groupingBy { it.kind.lowercase() to it.name.lowercase() }
            .eachCount()
        return raw.map { item ->
            val count = counts[item.kind.lowercase() to item.name.lowercase()] ?: 0
            if (count > 1) item.copy(hasNamesake = true) else item
        }
    }

    internal fun rejectedElementIds(
        obs: AccessibilityObservation,
        screen: CoreScreen,
        frontWindowId: Long?,
        fromUrl: String?,
        rejected: List<CoreRejectedTarget>,
    ): Set<Int> {
        if (rejected.isEmpty()) return emptySet()
        return buildControlSummaries(obs, screen, frontWindowId)
            .filter { isSummaryRejected(fromUrl, it, rejected) }
            .mapTo(mutableSetOf()) { it.id }
    }

    internal suspend fun visibleViewportTextExcludingRejected(
        screen: CoreScreen,
        fromUrl: String?,
        rejected: List<CoreRejectedTarget>,
    ): String {
        val obs = platform.observeAccessibility() ?: return ""
        val frontId = obs.windows.filter { !it.controllerOwned }.let(::selectFrontWindow)?.id?.toLong()
        return extractVisibleViewportText(obs, frontId, rejectedElementIds(obs, screen, frontId, fromUrl, rejected))
    }

    internal fun extractVisibleViewportText(
        obs: AccessibilityObservation,
        frontWindowId: Long?,
        excludedElementIds: Set<Int> = emptySet(),
    ): String {
        val lines = LinkedHashSet<String>()
        for (el in obs.elements) {
            if (!el.visible || el.controllerOwned || el.isProtected || el.id in excludedElementIds) continue
            if (frontWindowId != null && el.target.windowId != frontWindowId) continue
            for (candidate in listOf(el.label, el.value, el.hint, el.stateDescription)) {
                val cleaned = candidate?.replace(WHITESPACE, " ")?.trim()
                if (!cleaned.isNullOrEmpty()) lines.add(cleaned)
            }
        }
        return lines.joinToString("\n")
    }

    private fun extractVisibleUrl(obs: AccessibilityObservation, frontWindowId: Long?): String? =
        obs.elements.asSequence()
            .filter { el ->
                el.visible && !el.controllerOwned && !el.isProtected &&
                    (frontWindowId == null || el.target.windowId == frontWindowId)
            }
            .flatMap { el -> sequenceOf(el.value, el.label, el.hint) }
            .mapNotNull { raw ->
                val trimmed = raw?.trim()?.takeIf(String::isNotEmpty) ?: return@mapNotNull null
                runCatching { URI(trimmed) }.getOrNull()
                    ?.takeIf { it.scheme?.lowercase() in setOf("http", "https") && !it.host.isNullOrBlank() }
                    ?.normalize()?.toString()
            }
            .distinct()
            .toList()
            .singleOrNull()

    private fun selectFrontWindow(windows: List<AccessibilityWindowSnapshot>): AccessibilityWindowSnapshot? =
        windows.sortedWith(
            compareByDescending<AccessibilityWindowSnapshot> { it.active && it.focused }
                .thenByDescending { it.active }
                .thenByDescending { it.focused }
                .thenByDescending { it.layer },
        ).firstOrNull()

    private fun formatScreenNotes(
        frontTitle: String,
        url: String?,
        windows: List<CoreWindowSummary>,
        controls: List<CoreControlSummary>,
        media: String?,
    ): String = buildString {
        if (frontTitle.isNotBlank()) append("Front: ").append(frontTitle).append('\n')
        if (!url.isNullOrBlank()) append("URL: ").append(url).append('\n')
        if (media != null) append("Media: ").append(media).append('\n')
        if (windows.size > 1) {
            append("Windows: ")
            append(windows.joinToString(" | ") { it.title.ifBlank { it.program } })
            append('\n')
        }
        controls.forEach { c ->
            append('#').append(c.id).append(' ').append(c.kind)
            if (c.name.isNotBlank()) append(" \"").append(c.name.take(MAX_CONTROL_LABEL_CHARS)).append('"')
            if (c.state.isNotBlank()) append(" [").append(c.state).append(']')
            if (c.focused) append(" *focused*")
            if (c.selected) append(" *selected*")
            if (c.editable) append(" *editable*")
            if (c.mark != null) append(" mark=").append(c.mark.substringAfterLast('/'))
            append(" @").append(c.x).append(',').append(c.y).append('\n')
        }
    }.trimEnd()

    private fun parseNormBox(element: JsonElement?): DoubleArray? {
        val arr = element as? JsonArray ?: return null
        if (arr.size != 4) return null
        val values = arr.mapNotNull { (it as? JsonPrimitive)?.doubleOrNull }
        return if (values.size == 4 && values.all(Double::isFinite)) values.toDoubleArray() else null
    }

    private fun glanceDiff(a: ByteArray, b: ByteArray): Double {
        val len = min(a.size, b.size)
        if (len == 0) return 255.0
        var sum = 0L
        var count = 0
        for (i in 0 until len) {
            if (a[i] == CoreScreen.UNSEEN || b[i] == CoreScreen.UNSEEN) continue
            sum += abs((a[i].toInt() and 0xFF) - (b[i].toInt() and 0xFF))
            count++
        }
        return if (count == 0) 0.0 else sum.toDouble() / count.toDouble()
    }

    private fun filterLinesByQuery(text: String, query: String): String {
        val lines = text.lines()
        val q = query.trim().lowercase()
        if (q.isEmpty() || lines.isEmpty()) return text
        val tokens = q.split(WHITESPACE).filter(String::isNotBlank)
        val hits = lines.indices.filter { idx ->
            val hay = lines[idx].lowercase()
            hay.contains(q) || (tokens.size > 1 && tokens.all(hay::contains))
        }
        if (hits.isEmpty()) return ""
        val keep = BooleanArray(lines.size)
        hits.forEach { idx ->
            for (k in max(0, idx - 1)..min(lines.lastIndex, idx + 1)) keep[k] = true
        }
        return lines.filterIndexed { idx, _ -> keep[idx] }.joinToString("\n")
    }

    private fun offsetToUtf16(text: String, codePointOffset: Int): Int {
        var idx = 0
        var seen = 0
        while (idx < text.length && seen < codePointOffset) {
            idx = text.offsetByCodePoints(idx, 1)
            seen++
        }
        return idx
    }

    private fun takeCodePoints(text: String, maxCodePoints: Int): String {
        val count = text.codePointCount(0, text.length)
        return if (count <= maxCodePoints) text else text.substring(0, text.offsetByCodePoints(0, maxCodePoints))
    }

    private fun JsonObject.stringField(name: String): String? =
        (get(name) as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.contentOrNull

    private fun JsonObject.intField(name: String): Int? = (get(name) as? JsonPrimitive)?.intOrNull
    private fun JsonObject.longField(name: String): Long? = (get(name) as? JsonPrimitive)?.longOrNull
    private fun JsonObject.doubleField(name: String): Double? = (get(name) as? JsonPrimitive)?.doubleOrNull

    private companion object {
        val WHITESPACE = Regex("\\s+")
        const val DEFAULT_READ_CHARS = 8_000
        const val MAX_READ_CHARS = 128_000
        const val MAX_CONTROL_LABEL_CHARS = 120
        const val DEFAULT_SETTLE_TIMEOUT_MS = 1_500L
        const val SETTLE_POLL_MS = 120L
        const val SETTLE_MEAN_DIFF_THRESHOLD = 2.5
    }
}
