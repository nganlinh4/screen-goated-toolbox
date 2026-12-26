package dev.screengoated.toolbox.mobile.phonecontrol.core

import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSocket
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSocketConnector
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveSocketListener
import dev.screengoated.toolbox.mobile.shared.live.OkHttpGeminiLiveSocketConnector
import dev.screengoated.toolbox.mobile.shared.live.geminiLiveWebSocketRequest
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.util.ArrayDeque
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import okhttp3.Call
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okio.ByteString

/**
 * Handles `transport.*` host calls over Android's shared [OkHttpClient] and
 * [OkHttpGeminiLiveSocketConnector], keeping cancellation instantaneous and
 * passing raw Gemini Live JSON frames straight back to Rust.
 */
internal class AndroidHostTransport(
    private val httpClient: OkHttpClient,
    private val onStreamChunk: (reqId: Long, delta: String) -> Unit = { _, _ -> },
    private val socketConnectorFactory: (Request) -> GeminiLiveSocketConnector = { req ->
        OkHttpGeminiLiveSocketConnector(httpClient, req)
    },
) {
    private val nextId = AtomicLong(1L)
    private val inFlightCalls = ConcurrentHashMap<Long, Call>()
    private val liveSockets = ConcurrentHashMap<Long, RawLiveSocket>()
    private val closed = AtomicBoolean(false)

    fun handleCall(op: String, request: JsonObject): JsonElement = when (op) {
        "transport.http_post" -> httpPost(request)
        "transport.http_cancel" -> httpCancel(request)
        "transport.gemini_stream" -> geminiStream(request)
        "transport.ws_open" -> wsOpen(request)
        "transport.ws_send" -> wsSend(request)
        "transport.ws_poll" -> wsPoll(request)
        "transport.ws_close" -> wsClose(request)
        else -> throw IllegalArgumentException("Unsupported transport op: $op")
    }

    fun closeAll() {
        closed.set(true)
        inFlightCalls.values.forEach { call -> runCatching { call.cancel() } }
        inFlightCalls.clear()
        liveSockets.values.forEach { socket -> runCatching { socket.close() } }
        liveSockets.clear()
    }

    private fun httpPost(request: JsonObject): JsonElement {
        check(!closed.get()) { "Transport is closed" }
        val reqId = request.longField("req_id") ?: nextId.getAndIncrement()
        val url = request.stringField("url")?.takeIf(String::isNotBlank)
            ?: throw IllegalArgumentException("transport.http_post requires url")
        val bodyText = request.stringField("body").orEmpty()
        val timeoutMs = (request.longField("timeout_ms") ?: DEFAULT_HTTP_TIMEOUT_MS).coerceAtLeast(100L)
        val headers = parseHeaders(request["headers"])
        val contentType = headers.entries.firstOrNull { it.key.equals("Content-Type", ignoreCase = true) }
            ?.value
            ?: JSON_MEDIA_TYPE_TEXT
        val builder = Request.Builder()
            .url(url)
            .post(bodyText.toRequestBody(contentType.toMediaType()))
        headers.forEach { (name, value) ->
            if (!name.equals("Content-Type", ignoreCase = true)) {
                builder.header(name, value)
            }
        }
        val client = httpClient.newBuilder()
            .callTimeout(timeoutMs, TimeUnit.MILLISECONDS)
            .readTimeout(timeoutMs, TimeUnit.MILLISECONDS)
            .build()
        val call = client.newCall(builder.build())
        inFlightCalls[reqId] = call
        return try {
            call.execute().use { response ->
                val responseBody = response.body.string()
                buildJsonObject {
                    put("req_id", reqId)
                    put("status", response.code)
                    put("body", responseBody)
                }
            }
        } finally {
            inFlightCalls.remove(reqId, call)
        }
    }

    private fun httpCancel(request: JsonObject): JsonElement {
        val reqId = request.longField("req_id")
            ?: throw IllegalArgumentException("transport.http_cancel requires req_id")
        val call = inFlightCalls.remove(reqId)
        val cancelled = if (call != null) {
            call.cancel()
            true
        } else {
            false
        }
        return buildJsonObject {
            put("req_id", reqId)
            put("cancelled", cancelled)
        }
    }

    private fun geminiStream(request: JsonObject): JsonElement {
        check(!closed.get()) { "Transport is closed" }
        val reqId = request.longField("req_id") ?: nextId.getAndIncrement()
        val apiModel = request.stringField("api_model")?.takeIf(String::isNotBlank)
            ?: throw IllegalArgumentException("transport.gemini_stream requires api_model")
        val apiKey = request.stringField("api_key")?.takeIf(String::isNotBlank)
            ?: throw IllegalArgumentException("transport.gemini_stream requires api_key")
        val bodyJson = request["request_json"]?.toString()
            ?: request.stringField("body")
            ?: throw IllegalArgumentException("transport.gemini_stream requires request_json")
        val timeoutMs = (request.longField("timeout_ms") ?: DEFAULT_STREAM_TIMEOUT_MS).coerceAtLeast(500L)
        val endpoint = "$GEMINI_MODELS_BASE/${apiModel}:streamGenerateContent?alt=sse"
        val httpRequest = Request.Builder()
            .url(endpoint)
            .header("x-goog-api-key", apiKey)
            .header("Accept", "text/event-stream")
            .post(bodyJson.toRequestBody(JSON_MEDIA_TYPE_TEXT.toMediaType()))
            .build()
        val client = httpClient.newBuilder()
            .callTimeout(timeoutMs, TimeUnit.MILLISECONDS)
            .readTimeout(timeoutMs, TimeUnit.MILLISECONDS)
            .build()
        val call = client.newCall(httpRequest)
        inFlightCalls[reqId] = call
        return try {
            call.execute().use { response ->
                if (!response.isSuccessful) {
                    val errorBody = response.body.string().take(MAX_ERROR_BODY_CHARS)
                    throw IOException("Gemini HTTP ${response.code}: $errorBody")
                }
                val collected = StringBuilder()
                BufferedReader(InputStreamReader(response.body.byteStream(), Charsets.UTF_8)).use { reader ->
                    while (!call.isCanceled() && !closed.get()) {
                        val line = reader.readLine() ?: break
                        val trimmed = line.trim()
                        if (!trimmed.startsWith("data:")) continue
                        val payload = trimmed.removePrefix("data:").trim()
                        if (payload.isEmpty() || payload == "[DONE]") continue
                        val delta = extractSseTextDelta(payload)
                        if (delta.isNotEmpty()) {
                            collected.append(delta)
                            onStreamChunk(reqId, delta)
                        }
                    }
                }
                buildJsonObject {
                    put("req_id", reqId)
                    put("text", collected.toString())
                }
            }
        } finally {
            inFlightCalls.remove(reqId, call)
        }
    }

    private fun wsOpen(request: JsonObject): JsonElement {
        check(!closed.get()) { "Transport is closed" }
        val explicitUrl = request.stringField("url")?.takeIf(String::isNotBlank)
        val apiKey = request.stringField("api_key")?.takeIf(String::isNotBlank)
        val wsRequest = when {
            explicitUrl != null -> Request.Builder().url(explicitUrl).build()
            apiKey != null -> geminiLiveWebSocketRequest(apiKey)
            else -> throw IllegalArgumentException("transport.ws_open requires url or api_key")
        }
        val setupJson = request.stringField("setup_json")?.takeIf(String::isNotBlank)
        val openTimeoutMs = (request.longField("open_timeout_ms") ?: DEFAULT_WS_OPEN_TIMEOUT_MS)
            .coerceAtLeast(100L)
        val setupTimeoutMs = (request.longField("setup_timeout_ms") ?: DEFAULT_WS_SETUP_TIMEOUT_MS)
            .coerceAtLeast(100L)
        val requestedSocketId = request.longField("socket_id")
        val socketId = if (requestedSocketId != null) {
            nextId.updateAndGet { current -> maxOf(current, requestedSocketId + 1L) }
            requestedSocketId
        } else {
            nextId.getAndIncrement()
        }
        val rawSocket = RawLiveSocket(socketConnectorFactory(wsRequest))
        try {
            rawSocket.awaitOpen(openTimeoutMs)
            if (setupJson != null) {
                if (!rawSocket.sendText(setupJson)) {
                    throw IOException("Failed to send Gemini Live setup frame")
                }
                rawSocket.awaitSetupComplete(setupTimeoutMs)
            }
        } catch (error: Throwable) {
            rawSocket.close()
            throw error
        }
        liveSockets[socketId] = rawSocket
        return buildJsonObject {
            put("socket_id", socketId)
        }
    }

    private fun wsSend(request: JsonObject): JsonElement {
        val socketId = request.longField("socket_id")
            ?: throw IllegalArgumentException("transport.ws_send requires socket_id")
        val text = request.stringField("text")
            ?: throw IllegalArgumentException("transport.ws_send requires text")
        val socket = liveSockets[socketId]
            ?: throw IllegalStateException("WebSocket $socketId is not open")
        if (!socket.sendText(text)) {
            throw IOException("WebSocket $socketId rejected send")
        }
        return buildJsonObject { put("sent", true) }
    }

    private fun wsPoll(request: JsonObject): JsonElement {
        val socketId = request.longField("socket_id")
            ?: throw IllegalArgumentException("transport.ws_poll requires socket_id")
        val timeoutMs = (request.longField("timeout_ms") ?: DEFAULT_WS_POLL_TIMEOUT_MS)
            .coerceIn(0L, MAX_WS_POLL_TIMEOUT_MS)
        val socket = liveSockets[socketId]
            ?: return buildJsonObject {
                put("kind", "closed")
                put("code", JsonNull)
                put("reason", "socket not open")
            }
        return when (val event = socket.poll(timeoutMs)) {
            is RawSocketEvent.Frame -> buildJsonObject {
                put("kind", "frame")
                put("json", event.text)
            }
            is RawSocketEvent.Closed -> {
                liveSockets.remove(socketId, socket)
                buildJsonObject {
                    put("kind", "closed")
                    event.code?.let { put("code", it) } ?: put("code", JsonNull)
                    put("reason", event.reason)
                }
            }
            RawSocketEvent.Timeout -> buildJsonObject {
                put("kind", "timeout")
            }
        }
    }

    private fun wsClose(request: JsonObject): JsonElement {
        val socketId = request.longField("socket_id")
            ?: throw IllegalArgumentException("transport.ws_close requires socket_id")
        val socket = liveSockets.remove(socketId)
        socket?.close()
        return buildJsonObject { put("closed", socket != null) }
    }

    private fun parseHeaders(element: JsonElement?): Map<String, String> = when (element) {
        is JsonObject -> element.entries.mapNotNull { (k, v) ->
            (v as? JsonPrimitive)?.contentOrNull?.let { k to it }
        }.toMap()
        is JsonArray -> element.mapNotNull { entry ->
            val pair = entry as? JsonArray ?: return@mapNotNull null
            if (pair.size < 2) return@mapNotNull null
            val k = (pair[0] as? JsonPrimitive)?.contentOrNull ?: return@mapNotNull null
            val v = (pair[1] as? JsonPrimitive)?.contentOrNull ?: return@mapNotNull null
            k to v
        }.toMap()
        else -> emptyMap()
    }

    private fun JsonObject.stringField(name: String): String? =
        (get(name) as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.contentOrNull

    private fun JsonObject.longField(name: String): Long? =
        (get(name) as? JsonPrimitive)?.longOrNull

    private companion object {
        const val JSON_MEDIA_TYPE_TEXT = "application/json; charset=utf-8"
        const val GEMINI_MODELS_BASE = "https://generativelanguage.googleapis.com/v1beta/models"
        const val DEFAULT_HTTP_TIMEOUT_MS = 30_000L
        const val DEFAULT_STREAM_TIMEOUT_MS = 60_000L
        const val DEFAULT_WS_OPEN_TIMEOUT_MS = 10_000L
        const val DEFAULT_WS_SETUP_TIMEOUT_MS = 15_000L
        const val DEFAULT_WS_POLL_TIMEOUT_MS = 1_000L
        const val MAX_WS_POLL_TIMEOUT_MS = 30_000L
        const val MAX_ERROR_BODY_CHARS = 1_000
    }
}

internal fun extractSseTextDelta(payload: String): String {
    val root = runCatching { controlCoreJson.parseToJsonElement(payload) as? JsonObject }.getOrNull()
        ?: return ""
    val candidates = root["candidates"] as? JsonArray ?: return ""
    val out = StringBuilder()
    for (candidate in candidates) {
        val parts = ((candidate as? JsonObject)?.get("content") as? JsonObject)
            ?.get("parts") as? JsonArray ?: continue
        for (part in parts) {
            val obj = part as? JsonObject ?: continue
            val isThought = (obj["thought"] as? JsonPrimitive)?.booleanOrNull == true
            if (isThought) continue
            val text = (obj["text"] as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.contentOrNull
            if (!text.isNullOrEmpty()) out.append(text)
        }
    }
    return out.toString()
}

private sealed interface RawSocketEvent {
    data class Frame(val text: String) : RawSocketEvent
    data class Closed(val code: Int?, val reason: String) : RawSocketEvent
    data object Timeout : RawSocketEvent
}

private class RawLiveSocket(
    connector: GeminiLiveSocketConnector,
) {
    private val lock = ReentrantLock()
    private val condition = lock.newCondition()
    private val events = ArrayDeque<RawSocketEvent>()
    private var opened = false
    private var terminal: RawSocketEvent.Closed? = null
    private var totalQueuedBytes = 0
    private val closedLocally = AtomicBoolean(false)
    private val socket: GeminiLiveSocket = connector.connect(object : GeminiLiveSocketListener {
        override fun onOpen() {
            lock.withLock {
                opened = true
                condition.signalAll()
            }
        }

        override fun onText(payload: String) = enqueueFrame(payload)

        override fun onBinary(payload: ByteString) = enqueueFrame(payload.utf8())

        override fun onClosing(code: Int, reason: String) =
            terminate(RawSocketEvent.Closed(code, reason))

        override fun onClosed(code: Int, reason: String) =
            terminate(RawSocketEvent.Closed(code, reason))

        override fun onFailure(error: Throwable) =
            terminate(RawSocketEvent.Closed(null, error.message ?: "WebSocket failure"))
    })

    fun awaitOpen(timeoutMs: Long) {
        val deadlineNanos = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs)
        lock.withLock {
            while (!opened && terminal == null) {
                val remaining = deadlineNanos - System.nanoTime()
                if (remaining <= 0L) throw IOException("WebSocket open timed out")
                condition.awaitNanos(remaining)
            }
            if (!opened) {
                val closed = terminal ?: RawSocketEvent.Closed(null, "closed before open")
                throw IOException("WebSocket closed before open: ${closed.reason}")
            }
        }
    }

    fun awaitSetupComplete(timeoutMs: Long) {
        val deadlineNanos = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs)
        val preserved = ArrayList<RawSocketEvent.Frame>()
        while (true) {
            val remainingMs = TimeUnit.NANOSECONDS.toMillis(deadlineNanos - System.nanoTime())
            if (remainingMs <= 0L) {
                requeueFront(preserved)
                throw IOException("Gemini Live setup acknowledgement timed out")
            }
            when (val event = poll(remainingMs)) {
                is RawSocketEvent.Frame -> {
                    val obj = runCatching {
                        controlCoreJson.parseToJsonElement(event.text) as? JsonObject
                    }.getOrNull()
                    if (obj != null && obj.containsKey("setupComplete")) {
                        val hasExtra = POST_SETUP_KEYS.any(obj::containsKey)
                        if (hasExtra) preserved.add(event)
                        requeueFront(preserved)
                        return
                    }
                    if (obj != null && obj.containsKey("error")) {
                        throw IOException("Gemini Live setup error: ${obj["error"]}")
                    }
                    preserved.add(event)
                }
                is RawSocketEvent.Closed -> throw IOException("Gemini Live closed during setup: ${event.reason}")
                RawSocketEvent.Timeout -> {
                    requeueFront(preserved)
                    throw IOException("Gemini Live setup acknowledgement timed out")
                }
            }
        }
    }

    fun sendText(payload: String): Boolean = socket.send(payload)

    fun poll(timeoutMs: Long): RawSocketEvent {
        val deadlineNanos = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs)
        lock.withLock {
            while (true) {
                val next = events.pollFirst()
                if (next != null) {
                    if (next is RawSocketEvent.Frame) {
                        totalQueuedBytes = (totalQueuedBytes - next.text.length).coerceAtLeast(0)
                    }
                    return next
                }
                terminal?.let { return it }
                val remaining = deadlineNanos - System.nanoTime()
                if (remaining <= 0L) return RawSocketEvent.Timeout
                condition.awaitNanos(remaining)
            }
        }
    }

    fun close() {
        if (!closedLocally.compareAndSet(false, true)) return
        terminate(RawSocketEvent.Closed(1000, "closed locally"))
        runCatching { socket.close(1000, "closed locally") }
        runCatching { socket.cancel() }
    }

    private fun enqueueFrame(payload: String) {
        lock.withLock {
            if (terminal != null) return
            if (events.size >= MAX_QUEUED_FRAMES || totalQueuedBytes + payload.length > MAX_QUEUED_BYTES) {
                terminal = RawSocketEvent.Closed(1009, "receive buffer limit exceeded")
                condition.signalAll()
                return
            }
            events.addLast(RawSocketEvent.Frame(payload))
            totalQueuedBytes += payload.length
            condition.signalAll()
        }
    }

    private fun requeueFront(frames: List<RawSocketEvent.Frame>) {
        if (frames.isEmpty()) return
        lock.withLock {
            for (frame in frames.asReversed()) {
                events.addFirst(frame)
                totalQueuedBytes += frame.text.length
            }
            condition.signalAll()
        }
    }

    private fun terminate(event: RawSocketEvent.Closed) {
        lock.withLock {
            if (terminal == null) {
                terminal = event
                condition.signalAll()
            }
        }
    }

    private companion object {
        const val MAX_QUEUED_FRAMES = 256
        const val MAX_QUEUED_BYTES = 8 * 1024 * 1024
        val POST_SETUP_KEYS = setOf(
            "serverContent",
            "toolCall",
            "toolCallCancellation",
            "goAway",
            "sessionResumptionUpdate",
            "usageMetadata",
        )
    }
}
