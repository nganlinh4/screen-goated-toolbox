package dev.screengoated.toolbox.mobile.phonecontrol.tools

import dev.screengoated.toolbox.mobile.phonecontrol.authorization.PhoneControlConsequentialAuthorization
import dev.screengoated.toolbox.mobile.phonecontrol.authorization.RequestContractCandidateClient
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityConsequentialTarget
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.AccessibilityProviderResult
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.CONSEQUENTIAL_CONFIRMATION_REQUIRED
import dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility.PLATFORM_DISMISS_RISK

/**
 * The real session authority with a scripted request-contract quorum. With no
 * models the quorum never authorizes, so only a user turn after a block admits.
 */
internal fun testConsequentialCheckpoint(
    modelIds: List<String> = emptyList(),
    verdict: String = """{"authorized":false,"reason":"not requested"}""",
): PhoneControlConsequentialAuthorization = PhoneControlConsequentialAuthorization(
    modelIds = { modelIds },
    candidateClient = RequestContractCandidateClient { _, _, _ -> Result.success(verdict) },
)

internal fun consequentialTarget(
    nodeIdentity: String = "1:0.2:fixture:id/buy",
    packageOrSurface: String = "fixture.app",
) = AccessibilityConsequentialTarget(
    displayId = 0,
    windowId = 1,
    packageOrSurface = packageOrSurface,
    nodeIdentity = nodeIdentity,
    risk = PLATFORM_DISMISS_RISK,
    role = "button",
    label = "Buy now",
)

/** The provider's structural refusal of an unadmitted consequential activation. */
internal fun consequentialRefusal(
    target: AccessibilityConsequentialTarget = consequentialTarget(),
) = AccessibilityProviderResult.Failure(
    code = CONSEQUENTIAL_CONFIRMATION_REQUIRED,
    message = "needs confirmation",
    retryable = true,
    requiredUserStep = "confirm_consequential_action",
    consequentialTarget = target,
)
