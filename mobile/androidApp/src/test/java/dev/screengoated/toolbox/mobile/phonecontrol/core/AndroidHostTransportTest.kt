package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSocket
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSocketConnector
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import okhttp3.Interceptor
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.Assert.assertEquals
import org.junit.Test

class AndroidHostTransportTest {

    @Test
    fun wsReconnectAfterHttpRequestPreservesRequestedSocketIdAndPolls() {
        val client = OkHttpClient.Builder()
            .addInterceptor(
                Interceptor { chain ->
                    Response.Builder()
                        .request(chain.request())
                        .protocol(Protocol.HTTP_1_1)
                        .code(200)
                        .message("OK")
                        .body("{}".toResponseBody("application/json".toMediaType()))
                        .build()
                },
            )
            .build()
        var openedCount = 0
        val transport = AndroidHostTransport(
            httpClient = client,
            socketConnectorFactory = {
                openedCount += 1
                val index = openedCount
                GeminiLiveSocketConnector { listener ->
                    listener.onOpen()
                    listener.onText("""{"serverContent":{"turn":"$index"}}""")
                    object : GeminiLiveSocket {
                        override fun send(payload: String): Boolean = true
                        override fun close(code: Int, reason: String): Boolean = true
                        override fun cancel() = Unit
                    }
                }
            },
        )

        // Mirrors Rust's shared next_req counter: ws=1, http=2, reconnect ws=3.
        val open1 = transport.handleCall(
            "transport.ws_open",
            buildJsonObject {
                put("socket_id", 1L)
                put("url", "wss://example.test/live")
            },
        ).jsonObject
        assertEquals(1L, open1["socket_id"]!!.jsonPrimitive.long)

        val httpResp = transport.handleCall(
            "transport.http_post",
            buildJsonObject {
                put("req_id", 2L)
                put("url", "https://example.test/api")
                put("body", "{}")
            },
        ).jsonObject
        assertEquals(200L, httpResp["status"]!!.jsonPrimitive.long)

        val open2 = transport.handleCall(
            "transport.ws_open",
            buildJsonObject {
                put("socket_id", 3L)
                put("url", "wss://example.test/live")
            },
        ).jsonObject
        assertEquals(3L, open2["socket_id"]!!.jsonPrimitive.long)

        val poll2 = transport.handleCall(
            "transport.ws_poll",
            buildJsonObject {
                put("socket_id", 3L)
                put("timeout_ms", 200L)
            },
        ).jsonObject
        assertEquals("frame", poll2["kind"]!!.jsonPrimitive.content)
        assertEquals("""{"serverContent":{"turn":"2"}}""", poll2["json"]!!.jsonPrimitive.content)

        // Fallback when socket_id is omitted must not collide with requested id 3.
        val openFallback = transport.handleCall(
            "transport.ws_open",
            buildJsonObject {
                put("url", "wss://example.test/live")
            },
        ).jsonObject
        assertEquals(4L, openFallback["socket_id"]!!.jsonPrimitive.long)
    }

    @Test
    fun geminiStreamForwardsSseChunksIncrementallyBeforeCompletion() {
        val sseBody = buildString {
            appendLine("""data: {"candidates":[{"content":{"parts":[{"text":"hel"}]}}]}""")
            appendLine()
            appendLine("""data: {"candidates":[{"content":{"parts":[{"text":"lo","thought":true}]}}]}""")
            appendLine()
            appendLine("""data: {"candidates":[{"content":{"parts":[{"text":"lo!"}]}}]}""")
            appendLine()
            appendLine("data: [DONE]")
        }
        val chunks = mutableListOf<Pair<Long, String>>()
        val client = OkHttpClient.Builder()
            .addInterceptor { chain ->
                Response.Builder()
                    .request(chain.request())
                    .protocol(Protocol.HTTP_1_1)
                    .code(200)
                    .message("OK")
                    .body(sseBody.toResponseBody("text/event-stream".toMediaType()))
                    .build()
            }
            .build()
        val transport = AndroidHostTransport(
            httpClient = client,
            onStreamChunk = { reqId, delta -> chunks += reqId to delta },
        )
        val result = transport.handleCall(
            "transport.gemini_stream",
            buildJsonObject {
                put("req_id", 77L)
                put("api_model", "gemini-test")
                put("api_key", "key-test")
                put("request_json", buildJsonObject { put("contents", kotlinx.serialization.json.JsonArray(emptyList())) })
            },
        ).jsonObject
        assertEquals(listOf(77L to "hel", 77L to "lo!"), chunks)
        assertEquals("hello!", result["text"]!!.jsonPrimitive.content)
    }
}
