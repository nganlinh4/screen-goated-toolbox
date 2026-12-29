package dev.screengoated.toolbox.mobile.ui

import android.text.format.Formatter
import androidx.activity.ComponentActivity
import androidx.compose.runtime.collectAsState
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.screengoated.toolbox.mobile.history.HistoryPaths
import dev.screengoated.toolbox.mobile.history.HistoryPersistence
import dev.screengoated.toolbox.mobile.history.HistoryRepository
import dev.screengoated.toolbox.mobile.model.MobileThemeMode
import dev.screengoated.toolbox.mobile.storage.measureAppStorage
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyState
import dev.screengoated.toolbox.mobile.ui.i18n.englishMobileLocaleText
import dev.screengoated.toolbox.mobile.ui.theme.SgtMobileTheme
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.nio.file.Files

@RunWith(AndroidJUnit4::class)
class StorageCleanupTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun loweringTheLimitRemovesTheOldestAttachmentAndRefreshesTheOpenDialog() {
        val context = compose.activity.applicationContext
        val root = Files.createTempDirectory(context.cacheDir.toPath(), "retention").toFile()
        val paths = HistoryPaths(
            root, root.resolve("items.json"), root.resolve("settings.json"), root.resolve("media"), false,
        )
        try {
            HistoryPersistence(paths, Json).use { store ->
                val history = HistoryRepository(store)
                history.saveText("oldest", "a".repeat(4_000_000))
                repeat(10) { history.saveText("recent $it", "source $it") }
                compose.waitUntil(timeoutMillis = 15_000) { history.state.value.items.size == 11 }
                val oldest = history.state.value.items.single { it.text == "oldest" }
                val attachment = checkNotNull(history.mediaFileFor(oldest))
                val locale = englishMobileLocaleText()
                val transcripts = MutableStateFlow(TranslationGummyState())
                compose.setContent {
                    SgtMobileTheme(MobileThemeMode.LIGHT) {
                        ToolsAndStorageActions(
                            locale,
                            HistoryUiBundle(
                                state = history.state.collectAsState().value,
                                searchQuery = "",
                                onSearchQueryChanged = {},
                                onClearSearchQuery = {},
                                onMaxItemsChanged = history::updateMaxItems,
                                onMaxCreationItemsChanged = history::updateMaxCreationItems,
                                onDeleteItem = history::delete,
                                mediaProofForOpen = history::mediaProofForOpen,
                                onClearItems = history::clearAll,
                            ),
                            transcriptState = transcripts,
                            onTranscriptLimitChanged = {},
                            onDownloadedToolsClick = {},
                        )
                    }
                }
                fun measuredTotal() = runBlocking { measureAppStorage(context).total }
                fun awaitLabel(bytes: Long) {
                    val label = Formatter.formatShortFileSize(context, bytes)
                    compose.waitUntil(timeoutMillis = 15_000) {
                        compose.onAllNodesWithText(label).fetchSemanticsNodes().isNotEmpty()
                    }
                }
                compose.onNodeWithText(locale.history.storage.button).performClick()
                val before = measuredTotal()
                awaitLabel(before)
                compose.onNodeWithContentDescription(locale.historyTitle).performScrollTo()
                    .performSemanticsAction(SemanticsActions.SetProgress) { it(10f) }
                compose.waitUntil(timeoutMillis = 15_000) { history.state.value.cleanupRevision == 1L }
                assertEquals(10, store.loadSettings().maxItems)
                assertEquals(10, store.loadDatabase().items.size)
                assertFalse(attachment.exists())
                val after = measuredTotal()
                check(before - after > 3_900_000)
                awaitLabel(after)
            }
        } finally {
            root.deleteRecursively()
        }
    }
}
