package dev.screengoated.toolbox.mobile.service

import dev.screengoated.toolbox.mobile.shared.failure.UserFailure
import dev.screengoated.toolbox.mobile.shared.failure.mostActionable
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

internal class StaleTranslationRequestException : Exception()

/**
 * Every provider failed one translation request: [failure] is the most
 * actionable cause any of them met, over the last error (kept for logs).
 */
internal class TranslationProvidersFailed(
    val failure: UserFailure,
    cause: Throwable,
) : Exception(cause.message, cause)

/** The cause a failed translation stands for, keeping a provider chain's chosen one. */
internal fun translationFailure(error: Throwable): UserFailure =
    (error as? TranslationProvidersFailed)?.failure ?: UserFailure.fromThrowable(error)

internal suspend fun ensureTranslationRequestCurrent(isCurrent: () -> Boolean) {
    currentCoroutineContext().ensureActive()
    if (!isCurrent()) throw StaleTranslationRequestException()
}

internal suspend fun <T> withTranslationFallback(
    isCurrent: () -> Boolean,
    primary: suspend () -> T,
    fallback: suspend () -> T,
): T {
    return try {
        primary()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (stale: StaleTranslationRequestException) {
        throw stale
    } catch (primaryError: Exception) {
        ensureTranslationRequestCurrent(isCurrent)
        try {
            fallback()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (stale: StaleTranslationRequestException) {
            throw stale
        } catch (fallbackError: Exception) {
            val causes = listOf(translationFailure(primaryError), translationFailure(fallbackError))
            throw TranslationProvidersFailed(mostActionable(causes) ?: causes.last(), fallbackError)
        }
    }
}
