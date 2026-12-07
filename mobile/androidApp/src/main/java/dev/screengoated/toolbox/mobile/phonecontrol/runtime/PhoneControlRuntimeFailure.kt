package dev.screengoated.toolbox.mobile.phonecontrol.runtime

import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog as Log
import dev.screengoated.toolbox.mobile.shared.failure.FailureKind
import dev.screengoated.toolbox.mobile.shared.live.liveUserFailure

internal class PhoneControlRuntimeFailure(
    val code: PhoneControlRuntimeCode,
    override val message: String,
    override val cause: Throwable? = null,
) : RuntimeException(message, cause)

/**
 * Publishes what ended the runtime. A lost Live session names its real cause
 * (quota, key, model); any other failure keeps its own status unless the
 * shared classifier recognizes it.
 */
internal fun PhoneControlRuntimeStatusPublisher.publishRuntimeFailure(error: Throwable) {
    val runtimeFailure = error as? PhoneControlRuntimeFailure
    val code = runtimeFailure?.code ?: PhoneControlRuntimeCode.RUNTIME_FAILED
    val cause = if (runtimeFailure != null) runtimeFailure.cause else error
    Log.e("SGTPhoneControl", "runtime_failed code=${code.name.lowercase()}", cause)
    publish(
        running = false,
        phase = PhoneControlRuntimePhase.ERROR,
        code = code,
        message = error.message ?: "Phone Control stopped after a runtime failure.",
        failure = cause?.let(::liveUserFailure)?.takeIf {
            it.kind != FailureKind.OTHER || code == PhoneControlRuntimeCode.TRANSPORT_FAILED
        },
    )
}
