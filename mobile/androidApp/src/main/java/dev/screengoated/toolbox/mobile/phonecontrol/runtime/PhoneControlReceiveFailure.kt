package dev.screengoated.toolbox.mobile.phonecontrol.runtime

import dev.screengoated.toolbox.mobile.phonecontrol.PhoneControlLog as Log
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveLifecycleAdapter
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveLifecycleConnection
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionException
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSessionFailure

/** A receive failure reconnects only when a fresh session can clear it; the adapter keeps its cause. */
internal suspend fun observePhoneControlReceiveFailure(
    lifecycle: GeminiLiveLifecycleAdapter,
    connection: GeminiLiveLifecycleConnection,
    failure: GeminiLiveSessionFailure,
) {
    Log.w("SGTPhoneControl", "transport_receive_failed type=${failure::class.simpleName}")
    lifecycle.failed(connection.generation, GeminiLiveSessionException(failure))
}
