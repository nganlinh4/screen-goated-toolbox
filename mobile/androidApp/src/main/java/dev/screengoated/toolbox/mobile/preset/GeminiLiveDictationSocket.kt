package dev.screengoated.toolbox.mobile.preset

import dev.screengoated.toolbox.mobile.service.GeminiLiveSocketClient.LiveSocketEvent
import dev.screengoated.toolbox.mobile.service.LiveEventInbox
import dev.screengoated.toolbox.mobile.service.LiveTranscriptionPacing.AUDIO_STREAM_END_MESSAGE
import dev.screengoated.toolbox.mobile.service.awaitLiveSetup
import dev.screengoated.toolbox.mobile.service.buildGeminiS2sAudioPayload
import dev.screengoated.toolbox.mobile.service.closeLiveSocket
import dev.screengoated.toolbox.mobile.service.offerLiveServerFrame
import dev.screengoated.toolbox.mobile.service.sendLiveSetup
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveClosed
import dev.screengoated.toolbox.mobile.shared.live.GeminiLiveHttpFailure
import dev.screengoated.toolbox.mobile.shared.live.geminiLiveWebSocketRequest
import java.io.IOException
import java.util.concurrent.LinkedBlockingDeque
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString

/** One OkHttp socket of a preset dictation stream; callbacks of a retired socket are dropped. */
internal class GeminiLiveDictationSocket private constructor(
    private val socket: WebSocket,
    private val inbox: LiveEventInbox,
) : DictationLink {
    override val events: LinkedBlockingDeque<LiveSocketEvent>
        get() = inbox.events

    override fun sendAudio(samples: ShortArray): Boolean = socket.send(buildGeminiS2sAudioPayload(samples))

    override fun sendAudioStreamEnd(): Boolean = socket.send(AUDIO_STREAM_END_MESSAGE)

    override fun retire() {
        inbox.retire()
        socket.close(1000, "done")
        socket.cancel()
    }

    companion object {
        private const val SETUP_TIMEOUT_MS = 20_000L

        /**
         * Opens one session and waits for its setup. Returns null when
         * [stopped] while waiting; throws what refused or dropped it.
         */
        suspend fun open(
            httpClient: OkHttpClient,
            apiKey: String,
            setupPayload: String,
            stopped: () -> Boolean,
        ): GeminiLiveDictationSocket? {
            val inbox = LiveEventInbox()
            val setup = CompletableDeferred<Unit>()
            val socket = httpClient.newWebSocket(
                geminiLiveWebSocketRequest(apiKey),
                object : WebSocketListener() {
                    override fun onOpen(webSocket: WebSocket, response: Response) {
                        inbox.admit { sendLiveSetup(setup) { webSocket.send(setupPayload) } }
                    }

                    override fun onMessage(webSocket: WebSocket, text: String) {
                        inbox.admit { offerLiveServerFrame(text, inbox.events, setup) }
                    }

                    override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                        inbox.admit { offerLiveServerFrame(bytes.utf8(), inbox.events, setup) }
                    }

                    override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                        inbox.admit { closeLiveSocket(setup, inbox.events, GeminiLiveClosed.of(code, reason)) }
                    }

                    override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                        inbox.admit { closeLiveSocket(setup, inbox.events, GeminiLiveClosed.of(code, reason)) }
                    }

                    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                        val cause = response?.code?.let { GeminiLiveHttpFailure(it, t) } ?: t
                        inbox.admit { closeLiveSocket(setup, inbox.events, cause) }
                    }
                },
            )
            val link = GeminiLiveDictationSocket(socket, inbox)
            val ready = try {
                withTimeoutOrNull(SETUP_TIMEOUT_MS) { awaitLiveSetup(setup, stopped) }
            } catch (error: Throwable) {
                link.retire()
                throw error
            }
            if (ready == true) return link
            link.retire()
            if (ready == null) throw IOException("Gemini Live setup timed out")
            return null
        }
    }
}
