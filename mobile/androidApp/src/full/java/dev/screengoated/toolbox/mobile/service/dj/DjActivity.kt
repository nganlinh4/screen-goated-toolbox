package dev.screengoated.toolbox.mobile.service.dj

import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.os.Bundle
import android.widget.FrameLayout
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.addCallback
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import dev.screengoated.toolbox.mobile.SgtMobileApplication
import dev.screengoated.toolbox.mobile.ui.theme.SgtMobileTheme
import java.io.IOException
import kotlinx.coroutines.launch

/** Shows the open DJ, or opens one. Music goes on when this screen is left. */
class DjActivity : ComponentActivity(), DjScreen {
    private lateinit var words: DjWords
    private var stage by mutableStateOf<DjStage>(DjStage.Opening)
    private var asked by mutableStateOf<DjQuestion?>(null)
    private var look: DjLook? = null
    private val frame by lazy { FrameLayout(this) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val preferences = (application as SgtMobileApplication).appContainerOrNull?.repository?.currentUiPreferences()
        if (preferences == null) return finish()
        words = DjWords.of(preferences.uiLanguage)
        if (!DjPage.supported()) {
            Toast.makeText(this, words.oldWebView, Toast.LENGTH_LONG).show()
            return finish()
        }
        enableEdgeToEdge()
        followEdges()
        onBackPressedDispatcher.addCallback(this) { leave() }
        setContent {
            SgtMobileTheme(themeMode = preferences.themeMode) {
                DjStageView(
                    stage = stage,
                    words = words,
                    asked = asked,
                    page = frame,
                    onLook = { dark -> open(DjLook(preferences.uiLanguage, dark)) },
                    onAgain = { look?.let(::open) },
                    onAnswer = ::answer,
                )
            }
        }
    }

    /** Called at the start and when the theme of the phone changes. */
    private fun open(next: DjLook) {
        look = next
        stage = DjStage.Opening
        lifecycleScope.launch {
            val session = DjSession.current ?: try {
                val files = djPageFiles(applicationContext)
                DjSession.open(applicationContext, files, next)
            } catch (_: IOException) {
                stage = DjStage.NoPage
                return@launch
            }
            session.setLook(next)
            session.show(this@DjActivity, this@DjActivity, frame)
            session.see(this@DjActivity, lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED))
            stage = DjStage.Open
            ViewCompat.requestApplyInsets(frame)
        }
    }

    private fun followEdges() {
        ViewCompat.setOnApplyWindowInsetsListener(frame) { _, insets ->
            val covered = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val scale = resources.displayMetrics.density
            DjSession.current?.setEdges(
                DjEdges(covered.top / scale, covered.right / scale, covered.bottom / scale, covered.left / scale),
            )
            // The page does without the bars itself, and the keyboard may cover it.
            WindowInsetsCompat.CONSUMED
        }
    }

    override fun askToFetch(bytes: Long) {
        val metered = getSystemService(ConnectivityManager::class.java).isActiveNetworkMetered
        asked = DjQuestion(megabytes = (bytes / 1_000_000).toInt(), onMobileData = metered)
    }

    private fun answer(fetch: Boolean) {
        asked = null
        DjSession.current?.answer(fetch)
    }

    override fun leave() = finish()

    override fun onStart() {
        super.onStart()
        // The DJ closes when nobody came back to it for a while.
        DjSession.current?.see(this, visible = true) ?: look?.let(::open)
    }

    override fun onStop() {
        DjSession.current?.see(this, visible = false)
        super.onStop()
    }

    override fun onDestroy() {
        DjSession.current?.hide(this)
        super.onDestroy()
    }

    companion object {
        fun intent(context: Context): Intent =
            Intent(context, DjActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}
