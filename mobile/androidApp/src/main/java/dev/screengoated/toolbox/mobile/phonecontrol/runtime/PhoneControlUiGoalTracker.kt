package dev.screengoated.toolbox.mobile.phonecontrol.runtime

import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * Atomic single-resolution tracker correlating UI goal submissions with
 * terminal callbacks so superseded, delayed, voice (`goalId == null`), and
 * teardown events never consume a newer goal or resolve any goal twice.
 */
internal class PhoneControlUiGoalTracker(
    private val onFinished: (PhoneControlUiGoalCompletion) -> Unit,
) {
    private class TrackedUiGoal(
        val id: Long,
        val presentation: PhoneControlUiGoalPresentation,
    ) {
        val resolved = AtomicBoolean(false)
    }

    private val goalSeq = AtomicLong(1L)
    private val activeGoal = AtomicReference<TrackedUiGoal?>(null)

    fun beginSubmission(presentation: PhoneControlUiGoalPresentation): Long {
        val id = goalSeq.getAndIncrement()
        val next = TrackedUiGoal(id = id, presentation = presentation)
        val previous = activeGoal.getAndSet(next)
        if (previous != null) {
            resolve(previous, PhoneControlUiGoalOutcome.INTERRUPTED)
        }
        return id
    }

    fun markSubmissionFailed(goalId: Long) {
        val active = activeGoal.get()
        if (active != null && active.id == goalId) {
            activeGoal.compareAndSet(active, null)
        }
    }

    fun onTaskFinished(goalId: Long?, status: String) {
        if (goalId == null) return
        val active = activeGoal.get() ?: return
        if (active.id != goalId) return
        if (!activeGoal.compareAndSet(active, null)) return
        val outcome = if (status.trim().equals("done", ignoreCase = true)) {
            PhoneControlUiGoalOutcome.COMPLETED
        } else {
            PhoneControlUiGoalOutcome.INTERRUPTED
        }
        resolve(active, outcome)
    }

    fun resolveForProtectedCheckpoint(goalId: Long) {
        val active = activeGoal.get() ?: return
        if (active.id != goalId) return
        if (!activeGoal.compareAndSet(active, null)) return
        resolve(active, PhoneControlUiGoalOutcome.PROTECTED_CHECKPOINT)
    }

    fun resolveActiveInterrupted() {
        activeGoal.getAndSet(null)?.let { active ->
            resolve(active, PhoneControlUiGoalOutcome.INTERRUPTED)
        }
    }

    fun isConversationSurfaceSuppressed(): Boolean =
        activeGoal.get()?.presentation == PhoneControlUiGoalPresentation.SILENT

    private fun resolve(goal: TrackedUiGoal, outcome: PhoneControlUiGoalOutcome) {
        if (goal.resolved.compareAndSet(false, true)) {
            onFinished(PhoneControlUiGoalCompletion(goal.id, outcome))
        }
    }
}
