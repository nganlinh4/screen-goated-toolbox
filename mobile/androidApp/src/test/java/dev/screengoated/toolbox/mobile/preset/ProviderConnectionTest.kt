package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.shared.preset.BlockType
import dev.screengoated.toolbox.mobile.shared.preset.DefaultPresets
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ProviderConnectionTest {
    private val sent = LinkedBlockingQueue<Request>()
    private val httpClient = OkHttpClient.Builder().addInterceptor { chain ->
        sent += chain.request()
        Response.Builder().request(chain.request()).protocol(Protocol.HTTP_1_1).code(404).message("").build()
    }.build()
    private var now = 0L
    private val connection = ProviderConnection(httpClient) { now }
    private val settings = PresetRuntimeSettings()

    private fun presetFor(provider: PresetModelProvider) = DefaultPresets.all.first { preset ->
        preset.reachableBlocks().firstOrNull { it.blockType != BlockType.INPUT_ADAPTER }
            ?.let { PresetModelCatalog.getById(it.model)?.provider } == provider
    }

    @Test
    fun `starting a preset opens its first provider's connection once and sends no key`() {
        val preset = presetFor(PresetModelProvider.GROQ)
        val keys = ApiKeys(groqKey = "secret-key")

        connection.prepare(preset, keys, settings)
        val request = checkNotNull(sent.poll(5, TimeUnit.SECONDS))
        assertEquals("HEAD", request.method)
        assertEquals("https://api.groq.com/", request.url.toString())
        assertEquals(0, request.headers.size)

        connection.prepare(preset, keys, settings)
        assertNull(sent.poll(100, TimeUnit.MILLISECONDS))
        now += TimeUnit.SECONDS.toNanos(20)
        connection.prepare(preset, keys, settings)
        checkNotNull(sent.poll(5, TimeUnit.SECONDS))
    }

    @Test
    fun `a provider without a key is not contacted`() {
        connection.prepare(presetFor(PresetModelProvider.GROQ), ApiKeys(), settings)
        assertNull(sent.poll(100, TimeUnit.MILLISECONDS))
    }
}
