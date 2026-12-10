package dev.screengoated.toolbox.mobile.phonecontrol.authorization

import java.util.TreeSet

/**
 * Host-side ledger of refused consequential effects, ported from Windows
 * `uia_task/consequential_checkpoint.rs`. A block is keyed by the control's
 * stable identity, the verb and the structural risk. Code compares only
 * identities and turn order; the model interprets what the user said.
 * Callers serialize access.
 */
internal class ConsequentialCheckpointLedger {
    private data class Key(
        val displayId: Int,
        val windowId: Long,
        val packageOrSurface: String,
        val nodeIdentity: String,
        val risk: String,
        val verb: String,
    )

    private class Block(
        val key: Key,
        /** The first refusal; a user turn after it can answer the question. */
        val firstTurn: Long,
        /** The latest refusal; it holds page script and raw keys until the next user turn. */
        var lastTurn: Long,
    )

    private val blocks = ArrayDeque<Block>()
    private val userTurns = TreeSet<Long>()
    private var goalCompleted = false

    /**
     * Blocks belong to the active goal lineage. A turn after an accepted `done`
     * starts a new goal: it keeps only blocks refused in the immediately
     * preceding turn, because the model may ask and end its turn, so the user's
     * reply can start a new goal. A later unrelated goal finds none.
     */
    fun turnStarted(turnId: Long) {
        if (goalCompleted) blocks.removeAll { it.lastTurn + 1 < turnId }
        goalCompleted = false
    }

    fun goalCompleted() {
        goalCompleted = true
    }

    /** A turn that carries user-authored text; its id orders it after earlier refusals. */
    fun userTurnCommitted(turnId: Long) {
        userTurns += turnId
        while (userTurns.size > MAX_USER_TURNS) userTurns.pollFirst()
    }

    /**
     * Consumes the block of [effect] when a user turn was committed after it was
     * first refused and no later than [turnId], and returns that refused turn.
     */
    fun admitAfterUserTurn(effect: ConsequentialEffect, turnId: Long): Long? {
        val block = find(effect) ?: return null
        val answer = userTurns.higher(block.firstTurn) ?: return null
        if (answer > turnId) return null
        blocks.remove(block)
        return block.firstTurn
    }

    fun consume(effect: ConsequentialEffect) {
        find(effect)?.let(blocks::remove)
    }

    /** Records the refusal of [effect] in [turnId] and returns the block's first refused turn. */
    fun refuse(effect: ConsequentialEffect, turnId: Long): Long {
        find(effect)?.let { block ->
            block.lastTurn = turnId
            return block.firstTurn
        }
        if (blocks.size >= MAX_BLOCKS) blocks.removeFirst()
        blocks.addLast(Block(effect.key(), firstTurn = turnId, lastTurn = turnId))
        return turnId
    }

    /** The risk of a block refused in [turnId] on [packageOrSurface] (any surface when null). */
    fun pendingRisk(turnId: Long, packageOrSurface: String?): String? = blocks.firstOrNull { block ->
        block.lastTurn == turnId &&
            (packageOrSurface == null || block.key.packageOrSurface == packageOrSurface)
    }?.key?.risk

    private fun find(effect: ConsequentialEffect): Block? {
        val key = effect.key()
        return blocks.firstOrNull { it.key == key }
    }

    private fun ConsequentialEffect.key() = Key(
        displayId = target.displayId,
        windowId = target.windowId,
        packageOrSurface = target.packageOrSurface,
        nodeIdentity = target.nodeIdentity,
        risk = target.risk,
        verb = verb,
    )

    private companion object {
        const val MAX_BLOCKS = 32
        const val MAX_USER_TURNS = 64
    }
}
