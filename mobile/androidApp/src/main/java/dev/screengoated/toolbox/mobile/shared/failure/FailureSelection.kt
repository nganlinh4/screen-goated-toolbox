package dev.screengoated.toolbox.mobile.shared.failure

/**
 * The cause that tells the user most among several (Windows `most_actionable`):
 * something only they can fix, then a passing condition, then an unclassified
 * error. The earliest wins a tie, as on Windows.
 */
internal fun mostActionable(failures: List<UserFailure>): UserFailure? =
    failures.maxByOrNull { it.kind.actionability }

/**
 * Admits each failure kind once, so a run that keeps failing for one cause
 * shows it a single time (Windows `screen_translate::failure::OncePerCause`).
 */
internal class OncePerCause {
    private val shown = mutableSetOf<FailureKind>()

    @Synchronized
    fun first(kind: FailureKind): Boolean = shown.add(kind)
}
