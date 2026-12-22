package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.preset.BlockType

import kotlinx.serialization.Serializable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.util.Collections

enum class PresetModelProvider {
    GOOGLE,
    GROQ,
    OPENROUTER,
    NVIDIA,
    GOOGLE_GTX,
    GEMINI_LIVE,
    OLLAMA,
    QRSERVER,
    TAALAS,
}

internal fun PresetModelProvider.displayName(): String = when (this) {
    PresetModelProvider.GOOGLE,
    PresetModelProvider.GEMINI_LIVE,
    -> "Gemini"
    PresetModelProvider.GROQ -> "Groq"
    PresetModelProvider.OPENROUTER -> "OpenRouter"
    PresetModelProvider.NVIDIA -> "NVIDIA"
    PresetModelProvider.GOOGLE_GTX -> "Google Translate"
    PresetModelProvider.OLLAMA -> "Ollama"
    PresetModelProvider.QRSERVER -> "QR"
    PresetModelProvider.TAALAS -> "Taalas"
}

enum class PresetModelType {
    TEXT,
    VISION,
    AUDIO,
}

enum class PresetModelSource {
    BUILT_IN,
    USER,
    DISCOVERED,
}

enum class PresetReasoningPolicy {
    NOT_APPLICABLE,
    GEMINI_DISABLED,
    GEMINI_MINIMAL,
    GEMINI_LOW,
    OPENAI_NONE,
    OPENAI_LOW,
    LIVE_PROFILE,
}

enum class PresetVisionInputOrder {
    TEXT_FIRST,
    IMAGE_FIRST,
}

enum class PresetVisionMediaResolution {
    PROVIDER_DEFAULT,
}

enum class PresetVisionSamplingPolicy {
    PROVIDER_DEFAULT,
    QWEN3_GROQ_NON_THINKING,
}

enum class PresetStructuredOutputPolicy {
    UNSUPPORTED,
    PROMPT_ONLY,
    JSON_OBJECT,
    STRICT_JSON_SCHEMA,
}

@Serializable
data class CustomPresetModelDefinition(
    val id: String,
    val provider: PresetModelProvider = PresetModelProvider.OPENROUTER,
    val displayName: String,
    val fullName: String,
    val modelType: PresetModelType = PresetModelType.TEXT,
    val enabled: Boolean = true,
    val quotaEn: String = "Provider quota",
    val quotaVi: String = "Theo nhà cung cấp",
    val quotaKo: String = "공급자 기준",
    val supportsSearch: Boolean? = null,
)

data class PresetModelDescriptor(
    val id: String,
    val provider: PresetModelProvider,
    val fullName: String,
    val modelType: PresetModelType,
    val displayName: String,
    val nameVi: String = displayName,
    val nameKo: String = displayName,
    val isNonLlm: Boolean = false,
    val inputLanguageSet: String = "",
    val quotaEn: String = "",
    val quotaVi: String = "",
    val quotaKo: String = "",
    val source: PresetModelSource = PresetModelSource.BUILT_IN,
    val supportsSearchOverride: Boolean? = null,
    val searchToolEnabledByDefault: Boolean = false,
    val reasoningPolicy: PresetReasoningPolicy = PresetReasoningPolicy.NOT_APPLICABLE,
    val visionInputOrder: PresetVisionInputOrder = PresetVisionInputOrder.TEXT_FIRST,
    val visionMediaResolution: PresetVisionMediaResolution =
        PresetVisionMediaResolution.PROVIDER_DEFAULT,
    val visionSamplingPolicy: PresetVisionSamplingPolicy =
        PresetVisionSamplingPolicy.PROVIDER_DEFAULT,
    val visionMaxOutputTokens: Int? = dev.screengoated.toolbox.mobile.shared.preset.DEFAULT_VISION_MAX_OUTPUT_TOKENS,
    val visionMinimumDimension: Int? = null,
    val structuredOutputPolicy: PresetStructuredOutputPolicy =
        PresetStructuredOutputPolicy.UNSUPPORTED,
    val restatesOutput: Boolean = false,
    val intelligenceTier: Int? = null,
    val typicalLatencyMs: Int? = null,
    val performanceSource: String? = null,
) {
    fun localizedName(lang: String): String = when (lang) {
        "vi" -> nameVi
        "ko" -> nameKo
        else -> displayName
    }

    fun localizedQuota(lang: String): String = when (lang) {
        "vi" -> quotaVi
        "ko" -> quotaKo
        else -> quotaEn
    }
}

/** Row type of the generated `GeneratedPresetModelCatalogData.knownEndpoints`. */
internal data class KnownPresetEndpoint(
    val provider: PresetModelProvider,
    val fullName: String,
    val modelType: PresetModelType,
    val enabled: Boolean,
)

internal fun snapshotCustomModels(models: List<CustomPresetModelDefinition>): List<CustomPresetModelDefinition> =
    Collections.unmodifiableList(ArrayList(models))

object PresetCustomModelRegistry {
    @Volatile
    private var customModels: List<CustomPresetModelDefinition> = emptyList()
    private val mutableRevision = MutableStateFlow(0L)
    internal val revision = mutableRevision.asStateFlow()

    @Synchronized
    fun set(models: List<CustomPresetModelDefinition>) {
        customModels = snapshotCustomModels(models)
        mutableRevision.value += 1
    }

    fun definitions(): List<CustomPresetModelDefinition> = customModels

    fun descriptors(): List<PresetModelDescriptor> = customModels.mapNotNull { model ->
        if (model.id.isBlank() || model.fullName.isBlank() || !model.enabled) {
            null
        } else {
            PresetModelDescriptor(
                id = model.id,
                provider = model.provider,
                fullName = model.fullName,
                modelType = model.modelType,
                displayName = model.displayName.ifBlank { model.fullName },
                nameVi = model.displayName.ifBlank { model.fullName },
                nameKo = model.displayName.ifBlank { model.fullName },
                quotaEn = model.quotaEn,
                quotaVi = model.quotaVi,
                quotaKo = model.quotaKo,
                source = PresetModelSource.USER,
                supportsSearchOverride = model.supportsSearch,
            )
        }
    }
}

object PresetModelCatalog {
    private val builtInModels: List<PresetModelDescriptor> = GeneratedPresetModelCatalogData.models
    private val rawModels: List<PresetModelDescriptor>
        get() = builtInModels +
            PresetCustomModelRegistry.descriptors() +
            PresetModelFeed.discoveredModels()
    private val allModels: List<PresetModelDescriptor>
        get() {
            val merged = rawModels
            val feed = PresetModelFeed.current() ?: return merged
            val offered = rankedFeedModels(feed).mapNotNull { model ->
                feedModelType(model)?.let { model.endpoint to it }
            }.toSet()
            return merged.filter {
                it.provider != PresetModelProvider.NVIDIA ||
                    (it.fullName to it.modelType) in offered
            }
        }
    val models: List<PresetModelDescriptor>
        get() = allModels.sortedWith(displayComparator)

    private val byId: Map<String, PresetModelDescriptor>
        get() = rawModels.associateBy { it.id }

    fun getById(id: String): PresetModelDescriptor? = byId[id]

    internal fun builtInForEndpoint(
        provider: PresetModelProvider,
        fullName: String,
        modelType: PresetModelType,
    ): PresetModelDescriptor? = builtInModels.firstOrNull {
        it.provider == provider && it.fullName == fullName && it.modelType == modelType
    }

    fun forType(type: PresetModelType): List<PresetModelDescriptor> =
        models.filter { it.modelType == type }

    fun forBlockType(blockType: BlockType): List<PresetModelDescriptor> {
        val targetType = when (blockType) {
            BlockType.IMAGE -> PresetModelType.VISION
            BlockType.AUDIO -> PresetModelType.AUDIO
            else -> PresetModelType.TEXT
        }
        return forType(targetType)
    }

    fun dialogModels(): List<PresetModelDescriptor> = models
    fun runtimeModels(): List<PresetModelDescriptor> = allModels

    fun isNonLlm(id: String): Boolean = getById(id)?.isNonLlm == true

    fun supportsSearchById(id: String): Boolean = getById(id)?.let {
        it.supportsSearchOverride ?: supportsSearch(it.provider, it.fullName)
    } ?: false

    internal fun supportsTextSearch(model: PresetModelDescriptor): Boolean =
        model.modelType == PresetModelType.TEXT &&
            model.provider in setOf(PresetModelProvider.GOOGLE, PresetModelProvider.GROQ) &&
            (model.supportsSearchOverride ?: supportsSearch(model.provider, model.fullName))

    fun searchToolEnabledByDefaultById(id: String): Boolean =
        getById(id)?.searchToolEnabledByDefault == true

    fun supportsSearch(
        provider: PresetModelProvider,
        fullName: String,
    ): Boolean = modelProfile(provider, fullName)?.supportsSearchOverride ?: false

    fun geminiThinkingConfig(
        provider: PresetModelProvider,
        fullName: String,
    ): Map<String, Any>? =
        when (reasoningPolicy(provider, fullName)) {
            PresetReasoningPolicy.GEMINI_DISABLED -> mapOf("thinkingBudget" to 0)
            PresetReasoningPolicy.GEMINI_MINIMAL -> mapOf("thinkingLevel" to "MINIMAL")
            PresetReasoningPolicy.GEMINI_LOW -> mapOf("thinkingLevel" to "LOW")
            else -> null
        }

    /**
     * Never returns null for an endpoint that owns a thinking policy. Callers
     * attach this config only when it is non-null, so null would send no
     * thinkingConfig at all and let the provider apply its own default, which is
     * the opposite of the catalog's intent. Budget-policy endpoints keep their
     * floor rather than being raised to a level they do not express.
     */
    fun geminiImportantTaskThinkingConfig(
        provider: PresetModelProvider,
        fullName: String,
    ): Map<String, Any>? =
        when (reasoningPolicy(provider, fullName)) {
            PresetReasoningPolicy.GEMINI_MINIMAL,
            PresetReasoningPolicy.GEMINI_LOW,
            -> mapOf("thinkingLevel" to "LOW")
            PresetReasoningPolicy.GEMINI_DISABLED -> mapOf("thinkingBudget" to 0)
            else -> null
        }

    fun openAiReasoningEffort(
        provider: PresetModelProvider,
        fullName: String,
    ): String? =
        when (reasoningPolicy(provider, fullName)) {
            PresetReasoningPolicy.OPENAI_NONE -> "none"
            PresetReasoningPolicy.OPENAI_LOW -> "low"
            else -> null
        }

    private fun reasoningPolicy(
        provider: PresetModelProvider,
        fullName: String,
    ): PresetReasoningPolicy =
        GeneratedPresetModelCatalogData.endpointReasoningPolicies[provider to fullName]
            ?: modelProfile(provider, fullName)?.reasoningPolicy
            ?: PresetReasoningPolicy.NOT_APPLICABLE

    private fun modelProfile(
        provider: PresetModelProvider,
        fullName: String,
    ): PresetModelDescriptor? =
        allModels.firstOrNull { it.provider == provider && it.fullName == fullName }

    private val displayComparator =
        compareBy<PresetModelDescriptor>(
            { it.typicalLatencyMs ?: Int.MAX_VALUE },
            PresetModelDescriptor::id,
        )
}
