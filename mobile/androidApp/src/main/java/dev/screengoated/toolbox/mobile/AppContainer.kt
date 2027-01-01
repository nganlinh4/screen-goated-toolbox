package dev.screengoated.toolbox.mobile

import android.content.Context
import dev.screengoated.toolbox.mobile.helpassistant.HelpAssistantClient
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyRepository
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyRuntime
import dev.screengoated.toolbox.mobile.history.HistoryBackedPresetHistoryRecorder
import dev.screengoated.toolbox.mobile.history.HistoryPersistence
import dev.screengoated.toolbox.mobile.history.HistoryRepository
import dev.screengoated.toolbox.mobile.history.withHistoryStartup
import dev.screengoated.toolbox.mobile.creation.CreationHistoryMaintenance
import dev.screengoated.toolbox.mobile.preset.AudioApiClient
import dev.screengoated.toolbox.mobile.preset.AudioPresetLaunchStore
import dev.screengoated.toolbox.mobile.preset.ApiKeys
import dev.screengoated.toolbox.mobile.preset.PresetPersistence
import dev.screengoated.toolbox.mobile.preset.PresetRepository
import dev.screengoated.toolbox.mobile.preset.PresetRuntimeSettings
import dev.screengoated.toolbox.mobile.preset.ProviderConnection
import dev.screengoated.toolbox.mobile.preset.ModelFeedRepository
import dev.screengoated.toolbox.mobile.preset.TextApiClient
import dev.screengoated.toolbox.mobile.preset.VisionApiClient
import dev.screengoated.toolbox.mobile.model.AndroidLiveSessionRepository
import dev.screengoated.toolbox.mobile.model.PermissionSnapshotEvaluator
import dev.screengoated.toolbox.mobile.phonecontrol.memory.PhoneControlMemoryRepository
import dev.screengoated.toolbox.mobile.phonecontrol.runtime.PhoneControlMemoryStartup
import dev.screengoated.toolbox.mobile.service.GeminiS2sClient
import dev.screengoated.toolbox.mobile.service.GeminiLiveSocketClient
import dev.screengoated.toolbox.mobile.service.RealtimeTranslationClient
import dev.screengoated.toolbox.mobile.service.tts.AndroidTtsRuntimeService
import dev.screengoated.toolbox.mobile.service.tts.EdgeVoiceCatalogService
import dev.screengoated.toolbox.mobile.storage.ProjectionConsentStore
import dev.screengoated.toolbox.mobile.storage.SecureSettingsStore
import dev.screengoated.toolbox.mobile.shared.live.LiveSessionStore
import dev.screengoated.toolbox.mobile.shared.preset.Preset
import dev.screengoated.toolbox.mobile.updater.AppUpdateController
import dev.screengoated.toolbox.mobile.updater.createAppUpdateController
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import java.util.concurrent.TimeUnit

internal fun prepareAppStartup(recover: () -> Unit, publishModels: () -> Unit) {
    recover()
    publishModels()
}

class AppContainer private constructor(
    context: Context,
    val json: Json,
    val historyRepository: HistoryRepository,
    private val settingsStore: SecureSettingsStore,
) {
    private val appContext = context.applicationContext
    val toastBus = AppToastBus()

    val httpClient: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .writeTimeout(30, TimeUnit.SECONDS)
        .build()

    private val helpAssistantHttpClient: OkHttpClient = httpClient.newBuilder()
        .connectTimeout(30, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.MINUTES)
        .writeTimeout(15, TimeUnit.MINUTES)
        .callTimeout(0, TimeUnit.MILLISECONDS)
        .build()

    val projectionConsentStore = ProjectionConsentStore()
    val audioPresetLaunchStore = AudioPresetLaunchStore()
    private val permissionEvaluator = PermissionSnapshotEvaluator(projectionConsentStore)
    private val sessionStore = LiveSessionStore()
    private val edgeVoiceCatalogService = EdgeVoiceCatalogService(httpClient, settingsStore, json)
    val repository = AndroidLiveSessionRepository(
        context = appContext,
        store = sessionStore,
        settingsStore = settingsStore,
        permissionEvaluator = permissionEvaluator,
        projectionConsentStore = projectionConsentStore,
        overlaySupported = BuildConfig.OVERLAY_SUPPORTED,
        historyRepository = historyRepository,
        deferStartupPersistence = true,
    )
    private val modelFeedRepository = ModelFeedRepository(appContext, httpClient)
    private val languageDetector = dev.screengoated.toolbox.mobile.service.tts.DeviceLanguageDetector(appContext)
    val translationGummyRepository = TranslationGummyRepository(settingsStore, languageDetector)

    // The video downloader is sideload-only and owned by the full flavor's DownloaderHolder;
    // the Play flavor ships none of that code.
    val appUpdateController: AppUpdateController = createAppUpdateController(appContext, httpClient)

    private val textApiClient = TextApiClient(httpClient)
    val helpAssistantClient = HelpAssistantClient(appContext, helpAssistantHttpClient)
    val audioApiClient = AudioApiClient(
        appContext = appContext,
        httpClient = httpClient,
    )
    private val visionApiClient = VisionApiClient(httpClient)
    private val presetPersistence = PresetPersistence(appContext, json)
    internal fun currentPresetApiKeys() = ApiKeys(
        geminiKey = repository.currentApiKey(),
        groqKey = repository.currentGroqApiKey(),
        openRouterKey = repository.currentOpenRouterApiKey(),
        nvidiaKey = repository.currentNvidiaApiKey(),
        ollamaBaseUrl = repository.currentOllamaUrl(),
    )

    internal fun currentPresetRuntimeSettings(): PresetRuntimeSettings =
        settingsStore.loadPresetRuntimeSettings()

    private val providerConnection = ProviderConnection(httpClient)

    internal fun prepareProvider(preset: Preset) =
        providerConnection.prepare(preset, currentPresetApiKeys(), currentPresetRuntimeSettings())

    val geminiLiveSocketClient = GeminiLiveSocketClient(httpClient)
    val geminiS2sClient = GeminiS2sClient(appContext, httpClient)
    val realtimeTranslationClient = RealtimeTranslationClient(httpClient)
    val translationGummyRuntime = TranslationGummyRuntime(
        context = appContext,
        projectionConsentStore = projectionConsentStore,
        repository = translationGummyRepository,
        httpClient = httpClient,
    )
    val ttsRuntimeService = AndroidTtsRuntimeService(
        context = appContext,
        httpClient = httpClient,
        settingsStore = settingsStore,
        toastBus = toastBus,
        edgeVoiceCatalogService = edgeVoiceCatalogService,
    )

    internal val phoneControlMemoryRepository = PhoneControlMemoryRepository(appContext)
    private val phoneControlMemoryStartup = PhoneControlMemoryStartup(phoneControlMemoryRepository)

    init {
        prepareAppStartup(
            recover = { phoneControlMemoryStartup.recoverOnce() },
            publishModels = repository::publishDeferredCustomModels,
        )
    }

    val presetRepository = PresetRepository(
        textApiClient = textApiClient,
        audioApiClient = audioApiClient,
        visionApiClient = visionApiClient,
        apiKeys = {
            ApiKeys(
                geminiKey = repository.currentApiKey(),
                groqKey = repository.currentGroqApiKey(),
                openRouterKey = repository.currentOpenRouterApiKey(),
                nvidiaKey = repository.currentNvidiaApiKey(),
                ollamaBaseUrl = repository.currentOllamaUrl(),
            )
        },
        runtimeSettings = { settingsStore.loadPresetRuntimeSettings() },
        uiLanguage = { repository.currentUiPreferences().uiLanguage },
        overrideStore = presetPersistence,
        toastBus = toastBus,
        historyRecorder = HistoryBackedPresetHistoryRecorder(historyRepository),
    )

    init {
        modelFeedRepository.start()
        dev.screengoated.toolbox.mobile.uiassets.UiAssetStores.warmInBackground(appContext, httpClient)
        tidyFlavorStorage(appContext)
    }

    internal companion object {
        fun open(context: Context): AppContainer {
            val appContext = context.applicationContext
            val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
            val settings = SecureSettingsStore(appContext, json)
            val persistence = HistoryPersistence(appContext, json)
            return withHistoryStartup(persistence, persistence::close,
                onCreationLimitChanged = { CreationHistoryMaintenance.run(appContext) }) { history ->
                AppContainer(appContext, json, history, settings)
            }
        }
    }
}
