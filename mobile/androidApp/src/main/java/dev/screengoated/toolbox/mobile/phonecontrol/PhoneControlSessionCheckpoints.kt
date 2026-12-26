package dev.screengoated.toolbox.mobile.phonecontrol

import dev.screengoated.toolbox.mobile.phonecontrol.session.PhoneControlContractAssets
import dev.screengoated.toolbox.mobile.phonecontrol.session.validatedLiveDeclarations

/** Validates canonical Dual-Core Live contract declarations before starting a session. */
internal class PhoneControlSessionCheckpoints(assets: PhoneControlContractAssets) {
    init {
        validatedLiveDeclarations(assets.functionDeclarations)
    }
}
