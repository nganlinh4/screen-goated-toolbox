package dev.screengoated.toolbox.mobile.ui.i18n

import java.util.Locale

/**
 * Failure headlines and hints, matching the Windows `FailureLocaleText`
 * (`src/gui/locale/{en,ko,vi}/failure.rs`) word for word. Each pair is
 * (title, hint); `{provider}`, `{target}` and `{feature}` are filled by
 * `UserFailure.text`.
 */
internal data class UserFailureLocale(
    val missingKey: Pair<String, String>,
    val invalidKey: Pair<String, String>,
    val quotaExhausted: Pair<String, String>,
    val rateLimited: Pair<String, String>,
    val modelUnavailable: Pair<String, String>,
    val localModelMissing: Pair<String, String>,
    val unsupported: Pair<String, String>,
    val providerDisabled: Pair<String, String>,
    val regionUnsupported: Pair<String, String>,
    val inputTooLarge: Pair<String, String>,
    val contentBlocked: Pair<String, String>,
    val offline: Pair<String, String>,
    val connectionLost: Pair<String, String>,
    val localServerOffline: Pair<String, String>,
    val timeout: Pair<String, String>,
    val providerOutage: Pair<String, String>,
    val badResponse: Pair<String, String>,
    val accessDenied: Pair<String, String>,
    val microphoneUnavailable: Pair<String, String>,
    val audioOutputUnavailable: Pair<String, String>,
    val diskFull: Pair<String, String>,
    val fileAccessDenied: Pair<String, String>,
    val downloadDamaged: Pair<String, String>,
    val otherTitle: String,
    val otherHint: String,
    val unnamedFeature: String,
    /** Names text-to-speech in a notice for an unclassified cause. */
    val featureTextToSpeech: String,
    val rateLimitedUntil: Pair<String, String>,
    val pausedUntil: Pair<String, String>,
    val waitMoment: String,
    val waitSeconds: String,
    val waitMinutes: String,
    val waitHours: String,
) {
    companion object {
        fun forLanguage(rawCode: String): UserFailureLocale = when (rawCode.lowercase(Locale.US)) {
            "ko" -> koreanUserFailureLocale
            "vi" -> vietnameseUserFailureLocale
            else -> englishUserFailureLocale
        }
    }
}

internal val englishUserFailureLocale = UserFailureLocale(
    missingKey = "No {provider} API key" to "Add your {provider} API key in Settings.",
    invalidKey = "{provider} rejected the API key" to
        "Check the key in Settings. It may be mistyped, expired or revoked.",
    quotaExhausted = "{provider} quota reached" to
        "Your plan's request limit is used up. Wait a minute, or check your plan and billing with {provider}.",
    rateLimited = "{provider} is limiting requests" to
        "Too many requests at once. Wait a few seconds and try again.",
    modelUnavailable = "{target} is not available" to
        "This model was removed, or your key can't use it. Choose another model.",
    localModelMissing = "{target} isn't installed in Ollama" to
        "Download it with Ollama, or choose another model.",
    unsupported = "{target} can't do what this step asks" to
        "It doesn't support a feature the step uses, such as web search. Choose another model for the step.",
    providerDisabled = "{provider} is turned off in Settings" to
        "Turn it on in Settings, or choose a model from another provider.",
    regionUnsupported = "{provider} isn't available in your region" to "Choose a model from another provider.",
    inputTooLarge = "Too much input for {target}" to "Use shorter text, a smaller image or shorter audio.",
    contentBlocked = "{provider} blocked this request" to "The provider's safety filter refused this content.",
    offline = "Can't reach {provider}" to "Check your internet connection.",
    connectionLost = "Lost connection to {provider}" to
        "The connection dropped. Check your internet connection and try again.",
    localServerOffline = "Ollama isn't running" to "Start Ollama, or check its address in Settings.",
    timeout = "{provider} took too long to respond" to "Try again in a moment.",
    providerOutage = "{provider} is having problems" to "The service is down or overloaded. Try again later.",
    badResponse = "{target} sent an unusable answer" to "Try again, or choose another model.",
    accessDenied = "{provider} refused access" to
        "Your account or key isn't allowed to use this. Check your plan or the model's access.",
    microphoneUnavailable = "Microphone unavailable" to
        "Connect a microphone, close apps that use it, and allow microphone access in Android settings.",
    audioOutputUnavailable = "No audio output" to
        "Connect speakers or headphones, or check the output device in Android sound settings.",
    diskFull = "Not enough storage space" to "Free up space on the device and try again.",
    fileAccessDenied = "File is in use or protected" to "Close apps using the file, or choose another folder.",
    downloadDamaged = "Download was damaged or incomplete" to "Check your internet connection and try again.",
    otherTitle = "{feature} failed",
    otherHint = "Try again. If it keeps happening, the app log has the details.",
    unnamedFeature = "The request",
    featureTextToSpeech = "Text-to-speech",
    rateLimitedUntil = "{target} is rate-limited" to "Available again {wait}. Choose another model meanwhile.",
    pausedUntil = "{target} is paused after recent failures" to "Available again {wait}.",
    waitMoment = "in a moment",
    waitSeconds = "in about {n} s",
    waitMinutes = "in about {n} min",
    waitHours = "in about {n} h",
)
