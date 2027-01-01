package dev.screengoated.toolbox.mobile.service.dj

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.ViewGroup
import java.io.File
import kotlin.time.Duration.Companion.minutes
import org.json.JSONObject

/** What the page shows around its water. */
internal data class DjLook(val language: String, val dark: Boolean)

/** How far the bars and the camera reach into the page, in its own pixels. */
internal data class DjEdges(val top: Float = 0f, val right: Float = 0f, val bottom: Float = 0f, val left: Float = 0f)

/** What plays, for the notification and the lock screen. */
internal data class DjNow(val playing: Boolean = false, val names: String = "")

/** The screen that shows the page at the moment. */
internal interface DjScreen {
    /** The music engine must be fetched first, and it is big. */
    fun askToFetch(bytes: Long)

    fun leave()
}

/**
 * The open DJ: its page, its engine and its player. It can outlive its screen, because music goes on
 * while another app is in front. Everything here belongs to the main thread.
 */
internal class DjSession private constructor(
    private val app: Context,
    files: File,
    private val delivery: LiveMusicDelivery,
    private var look: DjLook,
) : DjPageListener {
    private val main = Handler(Looper.getMainLooper())
    private val page = DjPage(app, files, this)
    private val keeper = DjKeeper(app.contentResolver) { saved -> tell("dj-kept") { put("saved", saved) } }
    private val player = DjPlayer(app, ::remote)
    private val music = DjMusic(app, delivery, ::tellEngine) { block -> main.post { page.play(block) } }
    private val tired = Runnable { close() }
    private var edges = DjEdges()
    private var engine: JSONObject? = null
    private var screen: DjScreen? = null

    /** Somebody can look at the screen. Behind another app it still exists. */
    private var seen = false

    var now = DjNow()
        private set

    init {
        music.open()
    }

    fun show(on: DjScreen, screenContext: Context, parent: ViewGroup) {
        screen = on
        page.standIn(screenContext)
        (page.view.parent as? ViewGroup)?.removeView(page.view)
        parent.addView(page.view, ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    }

    fun see(on: DjScreen, visible: Boolean) {
        if (screen !== on) return
        seen = visible
        waitForSomebody()
    }

    /** The screen is gone. Only music keeps the DJ open without one. */
    fun hide(from: DjScreen) {
        if (screen !== from) return
        screen = null
        seen = false
        (page.view.parent as? ViewGroup)?.removeView(page.view)
        page.standIn(app)
        if (!now.playing) close()
    }

    fun setLook(next: DjLook) {
        look = next
        tellLook()
    }

    fun setEdges(next: DjEdges) {
        if (next == edges) return
        edges = next
        tellEdges()
    }

    /** The answer to [DjScreen.askToFetch]. */
    fun answer(fetch: Boolean) {
        if (fetch) delivery.get() else music.decline()
    }

    /** Somebody used the notification, the lock screen or the headphones, or another app plays. */
    fun remote(play: Boolean) = tell("dj-remote") { put("play", play) }

    override fun order(message: String) {
        when {
            message == "minimize_window" -> screen?.leave()
            message == "close_window" -> {
                val shown = screen
                close()
                shown?.leave()
            }
            message.startsWith("{") -> obey(JSONObject(message), message)
        }
    }

    private fun obey(order: JSONObject, message: String) {
        when (order.optString("do")) {
            "hello" -> {
                tellLook()
                tellEdges()
                engine?.let(page::tell)
            }
            "get" -> music.get { main.post { screen?.askToFetch(delivery.downloadBytes) } }
            "play", "steer", "more", "stop" -> music.send(message)
            "now" -> playsNow(DjNow(order.getBoolean("playing"), order.getString("names")))
            "file" -> keeper.begin(order.getString("name"), order.getLong("bytes"))
        }
    }

    override fun piece(bytes: ByteArray) {
        keeper.add(bytes)
    }

    override fun gone() {
        Log.w(TAG, "The page of the DJ is gone")
        order("close_window")
    }

    fun close() {
        if (current !== this) return
        current = null
        main.removeCallbacks(tired)
        screen = null
        now = DjNow()
        player.close()
        music.close()
        keeper.close()
        (page.view.parent as? ViewGroup)?.removeView(page.view)
        page.close()
    }

    private fun playsNow(next: DjNow) {
        if (next == now) return
        now = next
        player.show(next)
        waitForSomebody()
    }

    /** Without music and out of sight, the DJ must not keep the engine in memory for hours. */
    private fun waitForSomebody() {
        main.removeCallbacks(tired)
        if (!now.playing && !seen) main.postDelayed(tired, PATIENCE.inWholeMilliseconds)
    }

    private fun tellEngine(state: DjEngineState) {
        val news = JSONObject().put("type", "dj-engine").put("state", state.word)
        when (state) {
            is DjEngineState.Getting -> news.put("percent", state.percent)
            is DjEngineState.Ready -> news.put("blockMs", state.blockMs.toDouble())
            is DjEngineState.Full -> news.put("megabytes", state.megabytes)
            else -> Unit
        }
        main.post {
            engine = news
            page.tell(news)
        }
    }

    private fun tellLook() = tell("dj-settings") {
        put("lang", look.language).put("theme", if (look.dark) "dark" else "light")
    }

    private fun tellEdges() = tell("dj-phone") {
        put("top", edges.top.toDouble()).put("right", edges.right.toDouble())
            .put("bottom", edges.bottom.toDouble()).put("left", edges.left.toDouble())
    }

    private fun tell(type: String, more: JSONObject.() -> Unit) {
        val news = JSONObject().put("type", type).apply(more)
        main.post { page.tell(news) }
    }

    companion object {
        private const val TAG = "SGT-DJ"
        private val PATIENCE = 5.minutes

        @SuppressLint("StaticFieldLeak") // Only the app's own context is in there while no screen shows it.
        var current: DjSession? = null
            private set

        fun open(app: Context, files: File, look: DjLook): DjSession =
            current ?: DjSession(app, files, LiveMusicDelivery.get(app), look).also { current = it }
    }
}
