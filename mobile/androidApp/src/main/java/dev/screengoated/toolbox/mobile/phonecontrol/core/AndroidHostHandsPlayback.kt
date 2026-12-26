package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.phonecontrol.effect.PhoneControlEffectOwner
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Targeted and state-verified playback execution shared by [AndroidHostHandsSystem].
 *
 * Honors `player` before dispatching any global media key, skips redundant
 * commands when state already matches, polls cancellably for state confirmation,
 * and distinguishes command dispatch from verified playback state.
 */
internal class AndroidHostHandsPlayback(
    private val platform: HandsPlatform,
    private val verifyTimeoutMs: Long = DEFAULT_VERIFY_TIMEOUT_MS,
    private val verifyPollMs: Long = DEFAULT_VERIFY_POLL_MS,
    private val clockMs: () -> Long = System::currentTimeMillis,
    private val isInputHeld: () -> Boolean = { false },
) {
    suspend fun execute(
        rawAction: String,
        player: String?,
        volumePercent: Int?,
        guardCheck: () -> Boolean,
        owner: PhoneControlEffectOwner? = null,
    ): JsonObject {
        if (!guardCheck()) return stopped()
        val action = rawAction.trim().lowercase()
        val selector = player?.trim()?.takeIf(String::isNotEmpty)

        if (action in VOLUME_ACTIONS) {
            if (selector != null) {
                return playbackProblem(
                    code = "targeted_player_unavailable",
                    message = "Per-player volume control is unavailable for '$selector'; no global volume change was made.",
                    dispatched = false,
                    verified = false,
                    player = selector,
                )
            }
            if (!awaitReady(guardCheck)) return stopped()
            return wrapVolumeResult(action, volumePercent, owner)
        }

        if (selector != null) {
            return executeTargeted(action, selector, guardCheck, owner)
        }
        return executeGlobal(action, volumePercent, guardCheck, owner)
    }

    private suspend fun executeTargeted(
        action: String,
        selector: String,
        guardCheck: () -> Boolean,
        owner: PhoneControlEffectOwner?,
    ): JsonObject {
        val players = platform.targetablePlaybackPlayers() ?: return playbackProblem(
            code = "targeted_player_unavailable",
            message = "Targeted playback control is unavailable for '$selector'; no global media key was sent.",
            dispatched = false,
            verified = false,
            player = selector,
        )
        val matches = players.filter { it.id == selector }
        if (matches.isEmpty()) {
            return playbackProblem(
                code = "player_not_matched",
                message = "No active targetable player matched '$selector'; no global media key was sent.",
                dispatched = false,
                verified = false,
                player = selector,
            )
        }
        if (matches.size > 1) {
            return playbackProblem(
                code = "player_ambiguous",
                message = "Multiple active targetable players matched '$selector'; no global media key was sent.",
                dispatched = false,
                verified = false,
                player = selector,
            )
        }
        val target = matches.single()
        return when (action) {
            "status" -> {
                if (target.playing == null) {
                    playbackProblem(
                        code = "unverified",
                        message = "Player '$selector' did not report a readable playback state.",
                        dispatched = false,
                        verified = false,
                        player = target.id,
                    )
                } else {
                    playbackDone(action, dispatched = false, verified = true, playing = target.playing, player = target.id)
                }
            }
            "pause", "stop", "play", "resume" -> {
                val wantPlaying = action == "play" || action == "resume"
                if (target.playing == wantPlaying) {
                    return playbackDone(
                        action = action,
                        dispatched = false,
                        verified = true,
                        playing = target.playing,
                        player = target.id,
                    )
                }
                if (!awaitReady(guardCheck)) return stopped()
                val res = platform.controlTargetablePlayer(target.id, action, owner) ?: return playbackProblem(
                    code = "targeted_player_unavailable",
                    message = "Player '$selector' cannot be controlled directly; no global media key was sent.",
                    dispatched = false,
                    verified = false,
                    player = target.id,
                )
                if (res.stringField("code") == "operation_cancelled" || !guardCheck()) return stopped()
                if (res.booleanField("ok") != true) {
                    return playbackProblem(
                        code = res.stringField("code") ?: "player_command_failed",
                        message = res.stringField("error") ?: "Player '$selector' rejected '$action'.",
                        dispatched = false,
                        verified = false,
                        player = target.id,
                    )
                }
                verifyTargetState(
                    action = action,
                    playerId = target.id,
                    predicate = { it == wantPlaying },
                    guardCheck = guardCheck,
                    readState = { platform.targetablePlaybackPlayers()?.singleOrNull { p -> p.id == target.id }?.playing },
                )
            }
            "toggle" -> {
                val before = target.playing
                if (!awaitReady(guardCheck)) return stopped()
                val res = platform.controlTargetablePlayer(target.id, action, owner) ?: return playbackProblem(
                    code = "targeted_player_unavailable",
                    message = "Player '$selector' cannot be controlled directly; no global media key was sent.",
                    dispatched = false,
                    verified = false,
                    player = target.id,
                )
                if (res.stringField("code") == "operation_cancelled" || !guardCheck()) return stopped()
                if (res.booleanField("ok") != true) {
                    return playbackProblem(
                        code = res.stringField("code") ?: "player_command_failed",
                        message = res.stringField("error") ?: "Player '$selector' rejected '$action'.",
                        dispatched = false,
                        verified = false,
                        player = target.id,
                    )
                }
                if (before == null) {
                    return playbackProblem(
                        code = "unverified",
                        message = "Playback command 'toggle' was dispatched to '$selector', but prior state was unknown.",
                        dispatched = true,
                        verified = false,
                        player = target.id,
                    )
                }
                verifyTargetState(
                    action = action,
                    playerId = target.id,
                    predicate = { it != before },
                    guardCheck = guardCheck,
                    readState = { platform.targetablePlaybackPlayers()?.singleOrNull { p -> p.id == target.id }?.playing },
                )
            }
            "next", "previous" -> {
                if (!awaitReady(guardCheck)) return stopped()
                val res = platform.controlTargetablePlayer(target.id, action, owner) ?: return playbackProblem(
                    code = "targeted_player_unavailable",
                    message = "Player '$selector' cannot be controlled directly; no global media key was sent.",
                    dispatched = false,
                    verified = false,
                    player = target.id,
                )
                if (res.stringField("code") == "operation_cancelled" || !guardCheck()) return stopped()
                if (res.booleanField("ok") != true) {
                    return playbackProblem(
                        code = res.stringField("code") ?: "player_command_failed",
                        message = res.stringField("error") ?: "Player '$selector' rejected '$action'.",
                        dispatched = false,
                        verified = false,
                        player = target.id,
                    )
                }
                if (res.booleanField("track_changed") == true) {
                    playbackDone(action, dispatched = true, verified = true, playing = target.playing, player = target.id)
                } else {
                    playbackProblem(
                        code = "unverified",
                        message = "Playback command '$action' was dispatched to '$selector', but track change could not be verified.",
                        dispatched = true,
                        verified = false,
                        player = target.id,
                    )
                }
            }
            else -> playbackProblem(
                code = "unsupported_playback_action",
                message = "Unsupported playback action '$action'.",
                dispatched = false,
                verified = false,
                player = target.id,
            )
        }
    }

    private suspend fun executeGlobal(
        action: String,
        volumePercent: Int?,
        guardCheck: () -> Boolean,
        owner: PhoneControlEffectOwner?,
    ): JsonObject = when (action) {
        "status" -> {
            val active = platform.isMusicActive()
            if (active == null) {
                playbackProblem(
                    code = "playback_unavailable",
                    message = "Playback state is unavailable.",
                    dispatched = false,
                    verified = false,
                )
            } else {
                playbackDone("status", dispatched = false, verified = true, playing = active)
            }
        }
        "pause", "stop", "play", "resume" -> {
            val wantPlaying = action == "play" || action == "resume"
            val before = platform.isMusicActive()
            if (before != null && before == wantPlaying) {
                playbackDone(action, dispatched = false, verified = true, playing = before)
            } else {
                if (!awaitReady(guardCheck)) return stopped()
                val res = platform.mediaAction(action, volumePercent, owner)
                if (res.stringField("code") == "operation_cancelled" || !guardCheck()) {
                    stopped()
                } else if (res.booleanField("ok") != true) {
                    playbackProblem(
                        code = res.stringField("code") ?: "playback_dispatch_failed",
                        message = res.stringField("error") ?: "Playback action '$action' failed.",
                        dispatched = false,
                        verified = false,
                    )
                } else {
                    verifyTargetState(
                        action = action,
                        playerId = null,
                        predicate = { it == wantPlaying },
                        guardCheck = guardCheck,
                        readState = { platform.isMusicActive() },
                    )
                }
            }
        }
        "toggle" -> {
            val before = platform.isMusicActive()
            if (!awaitReady(guardCheck)) return stopped()
            val res = platform.mediaAction(action, volumePercent, owner)
            if (res.stringField("code") == "operation_cancelled" || !guardCheck()) return stopped()
            if (res.booleanField("ok") != true) {
                return playbackProblem(
                    code = res.stringField("code") ?: "playback_dispatch_failed",
                    message = res.stringField("error") ?: "Playback action '$action' failed.",
                    dispatched = false,
                    verified = false,
                )
            }
            if (before == null) {
                return playbackProblem(
                    code = "unverified",
                    message = "Playback command 'toggle' was dispatched, but prior state was unknown.",
                    dispatched = true,
                    verified = false,
                )
            }
            verifyTargetState(
                action = action,
                playerId = null,
                predicate = { it != before },
                guardCheck = guardCheck,
                readState = { platform.isMusicActive() },
            )
        }
        "next", "previous" -> {
            if (!awaitReady(guardCheck)) return stopped()
            val res = platform.mediaAction(action, volumePercent, owner)
            if (res.stringField("code") == "operation_cancelled" || !guardCheck()) return stopped()
            if (res.booleanField("ok") != true) {
                return playbackProblem(
                    code = res.stringField("code") ?: "playback_dispatch_failed",
                    message = res.stringField("error") ?: "Playback action '$action' failed.",
                    dispatched = false,
                    verified = false,
                )
            }
            if (res.booleanField("track_changed") == true) {
                playbackDone(action, dispatched = true, verified = true, playing = platform.isMusicActive())
            } else {
                playbackProblem(
                    code = "unverified",
                    message = "Media key '$action' was dispatched, but track change could not be verified.",
                    dispatched = true,
                    verified = false,
                    playing = platform.isMusicActive(),
                )
            }
        }
        else -> playbackProblem(
            code = "unsupported_playback_action",
            message = "Unsupported playback action '$action'.",
            dispatched = false,
            verified = false,
        )
    }

    private suspend fun verifyTargetState(
        action: String,
        playerId: String?,
        predicate: (Boolean) -> Boolean,
        guardCheck: () -> Boolean,
        readState: () -> Boolean?,
    ): JsonObject {
        val startedMs = clockMs()
        var lastObserved: Boolean? = null
        while (true) {
            if (!guardCheck()) return stopped()
            val observed = readState()
            lastObserved = observed
            if (observed != null && predicate(observed)) {
                return playbackDone(action, dispatched = true, verified = true, playing = observed, player = playerId)
            }
            val remaining = verifyTimeoutMs - (clockMs() - startedMs)
            if (remaining <= 0L) break
            if (!cancellableSleep(minOf(verifyPollMs, remaining), guardCheck)) return stopped()
        }
        return if (lastObserved == null) {
            playbackProblem(
                code = "unverified",
                message = "Playback command '$action' was dispatched, but playback state could not be observed.",
                dispatched = true,
                verified = false,
                player = playerId,
            )
        } else {
            playbackProblem(
                code = "playback_state_unchanged",
                message = "Playback command '$action' was dispatched, but observed playing=$lastObserved.",
                dispatched = true,
                verified = false,
                playing = lastObserved,
                player = playerId,
            )
        }
    }

    private suspend fun cancellableSleep(durationMs: Long, guardCheck: () -> Boolean): Boolean {
        var remaining = durationMs.coerceAtLeast(0L)
        while (remaining > 0L) {
            if (!guardCheck()) return false
            val slice = remaining.coerceAtMost(SLEEP_SLICE_MS)
            delay(slice)
            remaining -= slice
        }
        return guardCheck()
    }

    private suspend fun awaitReady(guardCheck: () -> Boolean): Boolean =
        awaitInputReadyLoop(isCancelled = { !guardCheck() }, isInputHeld = isInputHeld)

    private fun wrapVolumeResult(action: String, volumePercent: Int?, owner: PhoneControlEffectOwner?): JsonObject {
        val mapped = when (action) {
            "volume_up" -> "up"
            "volume_down" -> "down"
            "mute" -> "mute"
            "set_volume" -> "set"
            else -> return playbackProblem("unsupported_playback_action", "Unsupported volume action '$action'.", false, false)
        }
        val raw = platform.volumeAction(mapped, volumePercent, owner)
        if (raw.stringField("code") == "operation_cancelled") return stopped()
        val ok = raw.booleanField("ok") ?: (raw.stringField("status") == "done")
        val problemMsg = if (ok) null else raw.stringField("problem") ?: raw.stringField("error") ?: "Volume action '$action' failed."
        return coreAnswer(finishedSteps = if (ok) 1 else 0, of = 1, problem = problemMsg) {
            put("action", action)
            put("dispatched", ok)
            put("verified", ok)
            raw.forEach { (k, v) ->
                if (k != "ok" && k != "status" && k != "finished_steps" && k != "of" && k != "problem") {
                    put(k, v)
                }
            }
        }
    }

    private fun playbackDone(
        action: String,
        dispatched: Boolean,
        verified: Boolean,
        playing: Boolean?,
        player: String? = null,
    ): JsonObject = coreAnswer(finishedSteps = 1, of = 1) {
        put("action", action)
        put("dispatched", dispatched)
        put("verified", verified)
        playing?.let { put("playing", it) }
        player?.let { put("player", it) }
    }

    private fun playbackProblem(
        code: String,
        message: String,
        dispatched: Boolean,
        verified: Boolean,
        playing: Boolean? = null,
        player: String? = null,
    ): JsonObject = coreAnswer(finishedSteps = 0, of = 1, problem = message) {
        put("code", code)
        put("dispatched", dispatched)
        put("verified", verified)
        playing?.let { put("playing", it) }
        player?.let { put("player", it) }
    }

    private fun stopped(): JsonObject = coreAnswer(finishedSteps = 0, of = 1, stoppedBecause = "withdrawn")

    private companion object {
        const val DEFAULT_VERIFY_TIMEOUT_MS = 500L
        const val DEFAULT_VERIFY_POLL_MS = 50L
        const val SLEEP_SLICE_MS = 25L
        val VOLUME_ACTIONS = setOf("volume_up", "volume_down", "mute", "set_volume")
    }
}
