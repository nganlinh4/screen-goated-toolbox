package dev.screengoated.toolbox.mobile.preset

import android.util.Log
import dev.screengoated.toolbox.mobile.shared.preset.BlockType
import dev.screengoated.toolbox.mobile.shared.preset.Preset
import java.io.IOException
import java.util.EnumMap
import java.util.concurrent.TimeUnit
import okhttp3.Call
import okhttp3.Callback
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response

/**
 * Opens a connection to a preset's first provider while the user is still selecting, typing or
 * speaking, because opening a secure one can take as long as a short answer. The connection
 * waits in the shared pool, where the preset's own request finds it.
 */
internal class ProviderConnection(
    httpClient: OkHttpClient,
    private val now: () -> Long = System::nanoTime,
) {
    private val client = httpClient.newBuilder().callTimeout(OPEN_TIMEOUT_SECONDS, TimeUnit.SECONDS).build()
    private val prepared = EnumMap<PresetModelProvider, Long>(PresetModelProvider::class.java)

    fun prepare(preset: Preset, apiKeys: ApiKeys, settings: PresetRuntimeSettings) {
        val provider = preset.reachableBlocks().firstOrNull { it.blockType != BlockType.INPUT_ADAPTER }
            ?.let { PresetModelCatalog.getById(it.model)?.provider } ?: return
        val origin = provider.origin() ?: return
        if (!providerIsAvailable(provider, apiKeys, settings) || !claim(provider)) return
        client.newCall(Request.Builder().url(origin).head().build()).enqueue(CloseResponse)
    }

    /** Launches this close together share one prepared connection. */
    @Synchronized
    private fun claim(provider: PresetModelProvider): Boolean {
        val time = now()
        val last = prepared[provider]
        if (last != null && time - last < PREPARE_INTERVAL_NANOS) return false
        prepared[provider] = time
        return true
    }

    private object CloseResponse : Callback {
        override fun onResponse(call: Call, response: Response) = response.close()

        override fun onFailure(call: Call, e: IOException) {
            Log.i("SGTProvider", "${call.request().url.host} was not prepared: ${e.javaClass.simpleName}")
        }
    }

    private companion object {
        const val OPEN_TIMEOUT_SECONDS = 5L
        val PREPARE_INTERVAL_NANOS = TimeUnit.SECONDS.toNanos(20)
    }
}

private fun PresetModelProvider.origin(): String? = when (this) {
    PresetModelProvider.GOOGLE -> "https://generativelanguage.googleapis.com/"
    PresetModelProvider.GROQ -> "https://api.groq.com/"
    PresetModelProvider.OPENROUTER -> "https://openrouter.ai/api/v1"
    PresetModelProvider.NVIDIA -> "https://integrate.api.nvidia.com/"
    PresetModelProvider.GEMINI_LIVE,
    PresetModelProvider.OLLAMA,
    PresetModelProvider.GOOGLE_GTX,
    PresetModelProvider.QRSERVER,
    PresetModelProvider.TAALAS,
    -> null
}
