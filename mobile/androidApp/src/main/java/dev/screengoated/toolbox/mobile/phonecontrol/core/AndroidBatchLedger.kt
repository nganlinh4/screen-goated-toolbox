package dev.screengoated.toolbox.mobile.phonecontrol.core

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

internal sealed interface BatchPassCheckOutcome {
    data object Ok : BatchPassCheckOutcome
    data class Problem(val reason: String) : BatchPassCheckOutcome
    data class Stopped(val reason: String) : BatchPassCheckOutcome
    data class Unchecked(val reason: String) : BatchPassCheckOutcome
}

internal fun encodeBatchPassCheckRequest(
    goal: String,
    afterEach: String,
    passLabel: String,
    passIndex: Int,
    afterJpegB64: String,
    afterNotes: String,
    beforeNotes: String,
    changed: Boolean,
): ByteArray = buildJsonObject {
    put("goal", goal)
    put("after_each", afterEach)
    put("pass_label", passLabel)
    put("pass_index", passIndex)
    put("after_jpeg_b64", afterJpegB64)
    put("after_notes", afterNotes)
    put("before_notes", beforeNotes)
    put("changed", changed)
}.toString().toByteArray(Charsets.UTF_8)

internal fun decodeBatchPassCheckEnvelope(raw: ByteArray?): BatchPassCheckOutcome {
    if (raw == null || raw.isEmpty()) {
        return BatchPassCheckOutcome.Unchecked("empty batch pass check reply")
    }
    val root = runCatching {
        controlCoreJson.parseToJsonElement(raw.toString(Charsets.UTF_8)).jsonObjectOrNull()
    }.getOrNull() ?: return BatchPassCheckOutcome.Unchecked("malformed batch pass check JSON")
    val ok = root.strictBooleanField("ok")
        ?: return BatchPassCheckOutcome.Unchecked("malformed batch pass check envelope")
    if (!ok) {
        val code = root.stringField("code")
        val error = root.stringField("error")
        val detail = listOfNotNull(code, error).joinToString(": ")
            .ifBlank { "batch pass check unavailable" }
        return BatchPassCheckOutcome.Unchecked(detail)
    }
    val result = root["result"].jsonObjectOrNull()
        ?: return BatchPassCheckOutcome.Unchecked("missing batch pass check result")
    return when (val kind = result.stringField("kind")) {
        "ok" -> BatchPassCheckOutcome.Ok
        "problem" -> BatchPassCheckOutcome.Problem(
            result.stringField("reason").orEmpty().ifBlank { "batch pass verification failed" },
        )
        "stopped" -> BatchPassCheckOutcome.Stopped(
            result.stringField("reason").orEmpty().ifBlank { "withdrawn" },
        )
        "unchecked" -> BatchPassCheckOutcome.Unchecked(
            result.stringField("reason").orEmpty().ifBlank { "pass could not be checked" },
        )
        else -> BatchPassCheckOutcome.Unchecked(
            "unknown batch pass verdict kind '${kind.orEmpty()}'",
        )
    }
}

internal sealed interface BatchLedgerTurn {
    data class Next(val remaining: List<CoreControlSummary>) : BatchLedgerTurn
    data object NoneLeft : BatchLedgerTurn
    data object Unclear : BatchLedgerTurn
}

/**
 * Kotlin port of `native/control_core/src/hands_shared/batch_ledger.rs` with
 * duplicate-mark guards for Android views whose rows share a resource `viewId`.
 */
internal class AndroidBatchLedger {
    private data class DoneEntry(
        val summary: CoreControlSummary,
        val uniqueMark: String?,
        val wasUnique: Boolean,
        var byLabel: Boolean,
    ) {
        fun isKnownByLabel(): Boolean = byLabel || (wasUnique && !summary.owner.isNullOrBlank())
    }

    private data class WaitingEntry(
        val summary: CoreControlSummary,
        val uniqueMark: String?,
    )

    private val done = mutableListOf<DoneEntry>()
    private var waiting: List<WaitingEntry>? = null

    fun turn(now: List<CoreControlSummary>): BatchLedgerTurn {
        val uniqueMarks = computeUniqueMarks(now)
        if (hasAmbiguousDuplicates(now, uniqueMarks)) {
            return BatchLedgerTurn.Unclear
        }
        val currentWaiting = waiting
        if (currentWaiting != null) {
            val anchor = currentWaiting.ifEmpty {
                done.map { WaitingEntry(it.summary, it.uniqueMark) }
            }
            if (done.isNotEmpty() && anchor.isNotEmpty() && anchor.none { w ->
                    now.any { candidate -> matchesIdentity(w.summary, w.uniqueMark, candidate, uniqueMarks[candidate.id]) }
                }
            ) {
                done.forEach { it.byLabel = true }
            }
        }
        if (now.any { candidate ->
                done.any { entry ->
                    entry.byLabel && !entry.wasUnique && isCalledLike(entry.summary, candidate)
                }
            }
        ) {
            return BatchLedgerTurn.Unclear
        }
        val left = now.filterNot { candidate -> had(candidate, uniqueMarks[candidate.id]) }
        return if (left.isEmpty()) BatchLedgerTurn.NoneLeft else BatchLedgerTurn.Next(left)
    }

    fun begin(chosen: CoreControlSummary, now: List<CoreControlSummary>) {
        val uniqueMarks = computeUniqueMarks(now)
        waiting = now
            .filterNot { other ->
                matchesIdentity(chosen, uniqueMarks[chosen.id], other, uniqueMarks[other.id]) ||
                    had(other, uniqueMarks[other.id])
            }
            .map { other -> WaitingEntry(other, uniqueMarks[other.id]) }
        val namesakes = now.count { other -> isCalledLike(chosen, other) }
        val chosenUniqueMark = uniqueMarks[chosen.id]
        done.add(
            DoneEntry(
                summary = chosen,
                uniqueMark = chosenUniqueMark,
                wasUnique = namesakes < 2,
                byLabel = chosenUniqueMark == null && namesakes < 2 && !chosen.owner.isNullOrBlank(),
            ),
        )
    }

    fun scrolled() {
        waiting = null
    }

    private fun had(candidate: CoreControlSummary, candidateUniqueMark: String?): Boolean =
        done.any { entry ->
            matchesIdentity(entry.summary, entry.uniqueMark, candidate, candidateUniqueMark) ||
                (entry.isKnownByLabel() && isCalledLike(entry.summary, candidate))
        }

    private fun hasAmbiguousDuplicates(
        now: List<CoreControlSummary>,
        uniqueMarks: Map<Int, String?>,
    ): Boolean {
        for (i in now.indices) {
            val a = now[i]
            for (j in i + 1 until now.size) {
                val b = now[j]
                if (!isCalledLike(a, b)) continue
                val markA = uniqueMarks[a.id]
                val markB = uniqueMarks[b.id]
                if (markA == null || markB == null || markA == markB) {
                    return true
                }
            }
        }
        return false
    }

    private fun computeUniqueMarks(now: List<CoreControlSummary>): Map<Int, String?> {
        val counts = now.mapNotNull { it.mark?.takeIf(String::isNotBlank) }.groupingBy { it }.eachCount()
        return now.associate { item ->
            val raw = item.mark?.takeIf(String::isNotBlank)
            item.id to raw?.takeIf { counts[it] == 1 }
        }
    }

    private fun matchesIdentity(
        a: CoreControlSummary,
        aUniqueMark: String?,
        b: CoreControlSummary,
        bUniqueMark: String?,
    ): Boolean {
        if (aUniqueMark == null || bUniqueMark == null || aUniqueMark != bUniqueMark) {
            return false
        }
        return a.kind.equals(b.kind, ignoreCase = true) &&
            plainControlName(a.name) == plainControlName(b.name) &&
            isOwnedLike(a.owner, b.owner)
    }

    private fun isCalledLike(a: CoreControlSummary, b: CoreControlSummary): Boolean =
        a.kind.equals(b.kind, ignoreCase = true) &&
            plainControlName(a.name) == plainControlName(b.name) &&
            plainControlName(a.owner.orEmpty()) == plainControlName(b.owner.orEmpty())

    private fun isOwnedLike(aOwner: String?, bOwner: String?): Boolean {
        val aWords = plainControlName(aOwner.orEmpty()).split(' ').filter(String::isNotEmpty)
        val bWords = plainControlName(bOwner.orEmpty()).split(' ').filter(String::isNotEmpty)
        if (aWords.isEmpty() && bWords.isEmpty()) return true
        if (aWords.isEmpty() || bWords.isEmpty()) return false
        val shared = aWords.count { it in bWords }
        return shared * 2 >= maxOf(aWords.size, bWords.size)
    }
}
