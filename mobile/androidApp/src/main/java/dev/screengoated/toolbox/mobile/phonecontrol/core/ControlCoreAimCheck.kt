package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityElement
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

private const val MAX_ID_DRIFT = 30.0
private const val SAME_PAGE_STALE_SHARE = 0.78
private const val REJECTED_IOU_MIN = 0.5
private const val REJECTED_POINT_TOL = 25.0
private const val GOOD_ENOUGH = 45.0
private const val TIE = 0.5
private const val DISTANCE_WEIGHT = 0.04
private const val DISTANCE_CAP = 400.0
private const val PIXEL_STEP = 10
private const val CHANGED_CELLS = 6
private const val NEIGHBOURHOOD = 3
private const val AREA_MARGIN = 6
private val TAB_PREFIX_COUNT = Regex("^\\(\\d+\\)\\s+")

/**
 * Pure port of `native/control_core/src/eyes_shared/matching.rs::plain`.
 */
internal fun plainControlName(name: String): String {
    val head = name.substringBefore('\t')
    val out = StringBuilder(head.length)
    var gap = false
    var i = 0
    while (i < head.length) {
        val cp = head.codePointAt(i)
        val charLen = Character.charCount(cp)
        val isKeep = Character.isLetterOrDigit(cp) || (cp > 0x7F && !isFillerCodePoint(cp))
        if (isKeep) {
            if (gap && out.isNotEmpty()) out.append(' ')
            gap = false
            out.append(String(Character.toChars(cp)).lowercase())
        } else if (cp != '&'.code && !isInvisibleCodePoint(cp)) {
            gap = true
        }
        i += charLen
    }
    return out.toString()
}

private fun isFillerCodePoint(cp: Int): Boolean =
    Character.isWhitespace(cp) ||
        isInvisibleCodePoint(cp) ||
        cp in 0xE000..0xF8FF ||
        cp == '…'.code || cp == '·'.code || cp == '•'.code ||
        cp == '–'.code || cp == '—'.code || cp == '“'.code ||
        cp == '”'.code || cp == '’'.code || cp == '、'.code || cp == '。'.code

private fun isInvisibleCodePoint(cp: Int): Boolean =
    cp in 0x200B..0x200F || cp in 0x202A..0x202E || cp in 0x2060..0x2069 || cp == 0xFEFF

/**
 * Pure port of `native/control_core/src/eyes_shared/matching.rs::likeness`.
 * Returns `0.0..=100.0` where `100.0` is an exact normalized match.
 */
internal fun controlNameLikeness(wantedRaw: String, nameRaw: String): Double {
    val wanted = wantedRaw
    val name = nameRaw
    if (wanted.isEmpty() || name.isEmpty()) return 0.0
    if (wanted == name) return 100.0
    val wLen = wanted.codePointCount(0, wanted.length)
    val nLen = name.codePointCount(0, name.length)
    val longer = max(wLen, nLen).toDouble()
    val shorter = min(wLen, nLen).toDouble()
    val coverage = shorter / longer
    if (isWholeWordPrefix(name, wanted) || isWholeWordPrefix(wanted, name)) {
        return 72.0 + 20.0 * coverage
    }
    if (atWordStart(name, wanted) ||
        (shorter >= 3.0 && atWordStart(wanted, name)) ||
        hasOneWordMore(wanted, name)
    ) {
        return 48.0 + 24.0 * coverage
    }
    val wantedWords = wanted.split(' ')
    val nameWords = name.split(' ')
    val shared = wantedWords.count { it in nameWords }.toDouble()
    val share = shared / max(wantedWords.size, nameWords.size).toDouble()
    return if (share >= 0.5) 70.0 * share else 0.0
}

private fun isWholeWordPrefix(text: String, prefix: String): Boolean =
    text.startsWith(prefix) && (text.length == prefix.length || text[prefix.length] == ' ')

private fun hasOneWordMore(wanted: String, name: String): Boolean {
    val firstSpace = wanted.indexOf(' ')
    if (firstSpace >= 0 && wanted.substring(firstSpace + 1) == name) return true
    val lastSpace = wanted.lastIndexOf(' ')
    return lastSpace >= 0 && wanted.substring(0, lastSpace) == name
}

private fun atWordStart(text: String, part: String): Boolean {
    var from = 0
    while (true) {
        val idx = text.indexOf(part, from)
        if (idx < 0) return false
        val beforeAscii = idx > 0 && isAsciiAlnum(text[idx - 1])
        val firstAscii = part.isNotEmpty() && isAsciiAlnum(part[0])
        if (!(beforeAscii && firstAscii)) return true
        from = idx + 1
    }
}

private fun isAsciiAlnum(ch: Char): Boolean = ch in 'a'..'z' || ch in 'A'..'Z' || ch in '0'..'9'

internal sealed interface ControlPickResult {
    data class One(val summary: CoreControlSummary, val likeness: Double) : ControlPickResult
    data class Several(val summaries: List<CoreControlSummary>, val likeness: Double) : ControlPickResult
    data object None : ControlPickResult
}

/**
 * Pure port of `native/control_core/src/eyes_shared/matching.rs::pick`.
 * Scores exact/partial name likeness, penalizes disabled controls, and breaks
 * ties or weights proximity to [hint] in `0..=1000` model coordinates.
 */
internal fun pickControl(
    controls: List<CoreControlSummary>,
    wanted: String,
    hint: Pair<Double, Double>?,
): ControlPickResult {
    val wantedPlain = plainControlName(wanted)
    if (wantedPlain.isEmpty()) return ControlPickResult.None
    data class Scored(val score: Double, val rawLikeness: Double, val ctrl: CoreControlSummary)
    val scored = controls.mapNotNull { ctrl ->
        val raw = controlNameLikeness(wantedPlain, plainControlName(ctrl.name))
        if (raw < GOOD_ENOUGH) return@mapNotNull null
        var score = raw
        if (ctrl.state.contains("disabled", ignoreCase = true)) {
            score -= 25.0
        }
        if (hint != null) {
            val distance = hypot(ctrl.x.toDouble() - hint.first, ctrl.y.toDouble() - hint.second)
                .coerceAtMost(DISTANCE_CAP)
            score -= distance * DISTANCE_WEIGHT
        }
        Scored(score, raw, ctrl)
    }.sortedByDescending { it.score }
    val first = scored.firstOrNull() ?: return ControlPickResult.None
    val equal = scored.takeWhile { first.score - it.score < TIE }
    return if (equal.size == 1 || hint != null || sameSpot(equal.map { it.ctrl })) {
        ControlPickResult.One(first.ctrl, first.rawLikeness)
    } else {
        ControlPickResult.Several(equal.map { it.ctrl }, first.rawLikeness)
    }
}

private fun sameSpot(items: List<CoreControlSummary>): Boolean {
    val first = items.first().area
    return items.all { item ->
        val a = item.area
        first.contains(a.center().first, a.center().second) ||
            a.contains(first.center().first, first.center().second)
    }
}

/**
 * Pure port of `native/control_core/src/hands_shared/aim_check.rs::by_id_agrees`.
 */
internal fun byIdAgrees(
    targetName: String?,
    targetPoint: Pair<Double, Double>?,
    ctrl: CoreControlSummary,
    screen: CoreScreen,
): Boolean {
    if (!targetName.isNullOrBlank() &&
        controlNameLikeness(plainControlName(targetName), plainControlName(ctrl.name)) == 0.0
    ) {
        return false
    }
    if (targetPoint != null) {
        val (px, py) = screen.toPixels(targetPoint.first, targetPoint.second)
        val drift = hypot(ctrl.x.toDouble() - targetPoint.first, ctrl.y.toDouble() - targetPoint.second)
        val expanded = CoreArea(
            left = ctrl.area.left - AREA_MARGIN,
            top = ctrl.area.top - AREA_MARGIN,
            width = ctrl.area.width + AREA_MARGIN * 2,
            height = ctrl.area.height + AREA_MARGIN * 2,
        )
        if (!expanded.contains(px, py) && drift > MAX_ID_DRIFT) {
            return false
        }
    }
    return true
}

/**
 * Pure port of `native/control_core/src/hands_shared/aim_check.rs::is_one_of_several`.
 */
internal fun isOneOfSeveral(
    targetName: String?,
    targetPoint: Pair<Double, Double>?,
    known: CoreControlSummary,
    screen: CoreScreen,
): Boolean {
    if (targetName.isNullOrBlank() || targetPoint == null) return false
    val (px, py) = screen.toPixels(targetPoint.first, targetPoint.second)
    val expanded = CoreArea(
        left = known.area.left - AREA_MARGIN,
        top = known.area.top - AREA_MARGIN,
        width = known.area.width + AREA_MARGIN * 2,
        height = known.area.height + AREA_MARGIN * 2,
    )
    return known.hasNamesake &&
        plainControlName(targetName) == plainControlName(known.name) &&
        expanded.contains(px, py)
}

/**
 * Pure port of `native/control_core/src/hands_shared/aim_check.rs::is_stale_against`
 * backed by `eyes_shared/settle.rs` `changed_around` and `changed_share`.
 */
internal fun isStaleAgainst(
    prevWindow: Long?,
    curWindow: Long?,
    prevTitle: String?,
    curTitle: String?,
    beforeGlance: ByteArray,
    afterGlance: ByteArray,
    place: Pair<Int, Int>,
): Boolean {
    if (prevWindow != null && prevWindow != 0L && curWindow != prevWindow) {
        return true
    }
    if (!glanceChangedAround(beforeGlance, afterGlance, place)) {
        return false
    }
    val titleChanged = if (!prevTitle.isNullOrEmpty() && !curTitle.isNullOrEmpty()) {
        stripTabStatus(prevTitle) != stripTabStatus(curTitle)
    } else {
        false
    }
    return titleChanged || glanceChangedShare(beforeGlance, afterGlance) >= SAME_PAGE_STALE_SHARE
}

private fun stripTabStatus(title: String): String =
    title.trim().replace(TAB_PREFIX_COUNT, "")

private fun glanceDiffer(before: Byte, after: Byte): Boolean =
    before != CoreScreen.UNSEEN && after != CoreScreen.UNSEEN &&
        abs((before.toInt() and 0xFF) - (after.toInt() and 0xFF)) > PIXEL_STEP

/**
 * Pure port of `native/control_core/src/eyes_shared/settle.rs::changed`.
 */
internal fun glanceChanged(before: ByteArray, after: ByteArray): Boolean {
    if (before.size != after.size) return true
    var diff = 0
    for (i in before.indices) {
        if (glanceDiffer(before[i], after[i])) {
            diff += 1
            if (diff >= CHANGED_CELLS) return true
        }
    }
    return false
}

internal fun glanceChangedAround(before: ByteArray, after: ByteArray, place: Pair<Int, Int>): Boolean {
    val columns = CoreScreen.GLANCE_WIDTH
    val rows = CoreScreen.GLANCE_HEIGHT
    if (before.size != after.size || before.size != columns * rows) return true
    val col = (place.first * columns / 1001).coerceIn(0, columns - 1)
    val row = (place.second * rows / 1001).coerceIn(0, rows - 1)
    var changedCount = 0
    var seen = 0
    for (r in max(0, row - NEIGHBOURHOOD)..min(rows - 1, row + NEIGHBOURHOOD)) {
        for (c in max(0, col - NEIGHBOURHOOD)..min(columns - 1, col + NEIGHBOURHOOD)) {
            val idx = r * columns + c
            seen += 1
            if (glanceDiffer(before[idx], after[idx])) changedCount += 1
        }
    }
    return changedCount * 4 > seen
}

internal fun glanceChangedShare(before: ByteArray, after: ByteArray): Double {
    if (before.size != after.size || before.isEmpty()) return 1.0
    var seen = 0
    var diff = 0
    for (i in before.indices) {
        val a = before[i]
        val b = after[i]
        if (a != CoreScreen.UNSEEN && b != CoreScreen.UNSEEN) {
            seen += 1
            if (abs((a.toInt() and 0xFF) - (b.toInt() and 0xFF)) > PIXEL_STEP) diff += 1
        }
    }
    return if (seen == 0) 0.0 else diff.toDouble() / seen.toDouble()
}

/**
 * Pure port of `native/control_core/src/hands_shared/aim_check.rs::is_rejected_target`.
 */
internal fun isSummaryRejected(
    currentUrl: String?,
    summary: CoreControlSummary,
    rejected: List<CoreRejectedTarget>,
): Boolean {
    if (rejected.isEmpty()) return false
    val candidatePt = listOf(summary.x.toFloat(), summary.y.toFloat())
    return rejected.any { entry ->
        if (entry.fromUrl != null && currentUrl != null && entry.fromUrl != currentUrl) {
            return@any false
        }
        if (!entry.mark.isNullOrBlank() && !summary.mark.isNullOrBlank()) {
            return@any entry.mark == summary.mark
        }
        val sameName = entry.resolvedName.isNotBlank() &&
            plainControlName(entry.resolvedName) == plainControlName(summary.name) &&
            (entry.resolvedKind.isEmpty() || entry.resolvedKind == summary.kind) &&
            entry.owner?.let(::plainControlName) == summary.owner?.let(::plainControlName)
        if (!sameName) return@any false
        if (entry.area != null) {
            return@any entry.area.iou(summary.area) >= REJECTED_IOU_MIN
        }
        val pt = entry.modelPoint
        if (pt != null && pt.size >= 2) {
            return@any hypot(pt[0] - candidatePt[0], pt[1] - candidatePt[1]) <= REJECTED_POINT_TOL
        }
        true
    }
}

internal fun isPointRejected(
    currentUrl: String?,
    xNorm: Double,
    yNorm: Double,
    rejected: List<CoreRejectedTarget>,
): Boolean {
    if (rejected.isEmpty()) return false
    return rejected.any { entry ->
        if (entry.fromUrl != null && currentUrl != null && entry.fromUrl != currentUrl) {
            return@any false
        }
        val pt = entry.modelPoint ?: return@any false
        if (pt.size < 2) return@any false
        hypot(xNorm - pt[0], yNorm - pt[1]) <= REJECTED_POINT_TOL
    }
}

/**
 * Reads structural boolean toggle state from an [AccessibilityElement] without
 * locale/language string guessing. Returns `null` when state is not structurally exposed.
 */
internal fun readToggleState(element: AccessibilityElement): Boolean? {
    element.checked?.let { return it }
    if ("select" in element.actions || element.selected) {
        return element.selected
    }
    return null
}
