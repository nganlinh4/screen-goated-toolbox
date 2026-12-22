package dev.screengoated.toolbox.mobile.helpassistant

import dev.screengoated.toolbox.mobile.preset.GeneratedPresetModelCatalogData
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText

internal val PRIMARY_MODEL: String = GeneratedPresetModelCatalogData.helpAssistantModelChain[0]
internal val FALLBACK_MODEL: String = GeneratedPresetModelCatalogData.helpAssistantModelChain[1]
const val MAX_OUTPUT_TOKENS = 4096

/** How long to look up excerpts by meaning before ranking them by keywords. */
internal const val LOOKUP_TIMEOUT_MS = 10_000L

/** How long the primary model may take before the fallback model is asked. */
internal const val PRIMARY_TIMEOUT_MS = 30_000L
internal const val FALLBACK_TIMEOUT_MS = 120_000L

data class HelpAssistantRequest(
    val question: String,
    val uiLanguage: String,
    val geminiApiKey: String,
)

internal fun helpPlaceholder(locale: MobileLocaleText): String =
    locale.helpAssistantRestPlaceholder

internal fun helpLoadingMessage(locale: MobileLocaleText): String =
    locale.helpAssistantRestLoading

internal fun helpResultMarkdown(question: String, answer: String): String =
    "### $question\n\n$answer"

internal fun helpErrorMarkdown(message: String): String =
    "## ❌ Error\n\n$message"
