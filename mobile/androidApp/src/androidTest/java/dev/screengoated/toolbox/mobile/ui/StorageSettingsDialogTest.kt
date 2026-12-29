package dev.screengoated.toolbox.mobile.ui

import android.graphics.Bitmap
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Surface
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.espresso.Espresso.pressBack
import androidx.test.platform.app.InstrumentationRegistry
import dev.screengoated.toolbox.mobile.translationgummy.TranscriptControls
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyState
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyTranscriptItem
import dev.screengoated.toolbox.mobile.translationgummy.TranslationGummyTranscriptRole
import kotlinx.coroutines.flow.MutableStateFlow
import dev.screengoated.toolbox.mobile.creation.CreationHistoryEntry
import dev.screengoated.toolbox.mobile.creation.CreationNativeUiState
import dev.screengoated.toolbox.mobile.creation.CreationSavedResults
import dev.screengoated.toolbox.mobile.creation.CreationTool
import dev.screengoated.toolbox.mobile.history.HistoryItem
import dev.screengoated.toolbox.mobile.history.HistoryType
import dev.screengoated.toolbox.mobile.history.HistoryUiState
import dev.screengoated.toolbox.mobile.model.MobileThemeMode
import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText
import dev.screengoated.toolbox.mobile.ui.i18n.englishMobileLocaleText
import dev.screengoated.toolbox.mobile.ui.i18n.koreanMobileLocaleText
import dev.screengoated.toolbox.mobile.ui.i18n.vietnameseMobileLocaleText
import dev.screengoated.toolbox.mobile.ui.theme.SgtMobileTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

@RunWith(AndroidJUnit4::class)
class StorageSettingsDialogTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun englishLight() = exercise(englishMobileLocaleText(), MobileThemeMode.LIGHT, "en")

    @Test
    fun koreanDark() = exercise(koreanMobileLocaleText(), MobileThemeMode.DARK, "ko")

    @Test
    fun vietnameseLargerText() = exercise(vietnameseMobileLocaleText(), MobileThemeMode.LIGHT, "vi", 1.3f)

    @Test
    fun creationBatchesShowTheirScopeAndDisableWhileRunning() {
        val locale = englishMobileLocaleText()
        val common = locale.creationApps.common
        var tool by mutableStateOf(CreationTool.IMAGE_TO_SVG)
        var busy by mutableStateOf(false)
        var empty by mutableStateOf(false)
        var calls = 0
        compose.setContent {
            SgtMobileTheme(MobileThemeMode.LIGHT) {
                Surface(Modifier.fillMaxSize()) {
                    Column(Modifier.safeDrawingPadding().padding(12.dp)) {
                        val entry = CreationHistoryEntry("1", tool = tool.wireName, sourcePath = "",
                            outputName = "Sample", outputPath = "", createdAtMs = 1L)
                        CreationSavedResults(
                            tool, CreationNativeUiState(
                                history = if (empty) emptyList() else listOf(entry),
                                deletingHistory = busy,
                            ), locale, androidx.compose.material3.MaterialTheme.colorScheme.primary,
                            onSelect = {}, onDeleteAll = { calls++; busy = true },
                        )
                    }
                }
            }
        }
        for ((index, current) in listOf(CreationTool.IMAGE_TO_SVG, CreationTool.IMAGE_TO_3D).withIndex()) {
            compose.runOnIdle { tool = current; busy = false; empty = false }
            val label = if (current == CreationTool.IMAGE_TO_SVG) common.deleteAllSvgFiles else common.deleteAllProjects
            val clear = compose.onNodeWithText(label)
            clear.assertIsDisplayed()
            compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.SetProgress)).assertCountEquals(0)
            capture("collection-${current.wireName}")
            clear.performClick()
            clear.assertIsNotEnabled()
            compose.runOnIdle { assertEquals(index + 1, calls); empty = true }
            compose.onAllNodesWithText(label).assertCountEquals(0)
        }
    }

    @Test
    fun collectionScreensClearDirectlyWithoutLimitEditors() {
        val locale = englishMobileLocaleText()
        var history by mutableStateOf(true)
        var clears = 0
        compose.setContent {
            SgtMobileTheme(MobileThemeMode.DARK) {
                Surface(Modifier.fillMaxSize()) {
                    Column(Modifier.safeDrawingPadding().padding(12.dp)) {
                        if (history) {
                            HistorySection(
                                state = HistoryUiState(items = listOf(HistoryItem(1L, "", HistoryType.TEXT, "Sample", ""))),
                                searchQuery = "", locale = locale, onSearchQueryChanged = {}, onClearSearchQuery = {},
                                onDeleteItem = {}, mediaProofForOpen = { null }, onClearAll = { clears++ },
                            )
                        } else {
                            TranscriptControls(
                                state = TranslationGummyState(transcripts = listOf(
                                    TranslationGummyTranscriptItem(2L, TranslationGummyTranscriptRole.INPUT, "Sample", true, 1L),
                                )),
                                locale = locale, onClear = { clears++ },
                            )
                        }
                    }
                }
            }
        }
        for ((index, screen) in listOf("history", "transcripts").withIndex()) {
            compose.runOnIdle { history = index == 0 }
            compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.SetProgress)).assertCountEquals(0)
            val clear = compose.onNodeWithText(locale.historyClearAll)
            clear.assertIsDisplayed()
            capture("collection-$screen")
            clear.performClick()
            compose.runOnIdle { assertEquals(index + 1, clears) }
        }
    }

    private fun exercise(
        locale: MobileLocaleText,
        mode: MobileThemeMode,
        code: String,
        scale: Float = 1f,
    ) {
        val labels = locale.history.storage
        val updates = mutableListOf<Pair<String, Int>>()
        var toolOpens = 0
        val transcripts = MutableStateFlow(TranslationGummyState())
        val transcriptLabel = locale.transcriptRows
        val items = List(42) { HistoryItem(it.toLong(), "", HistoryType.TEXT, "", "") }
        var history by mutableStateOf(HistoryUiState(items = items))
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, scale)) {
                SgtMobileTheme(mode) {
                    Surface(Modifier.fillMaxSize()) {
                        Column(
                            Modifier.safeDrawingPadding().verticalScroll(rememberScrollState()).padding(12.dp),
                        ) {
                            // Start near the bottom of a long settings page.
                            Spacer(Modifier.height(520.dp))
                            Column(Modifier.testTag("storage-actions")) {
                                ToolsAndStorageActions(
                                    locale,
                                    HistoryUiBundle(
                                        state = history,
                                        searchQuery = "filter",
                                        onSearchQueryChanged = {},
                                        onClearSearchQuery = {},
                                        onMaxItemsChanged = { value ->
                                            history = history.copy(maxItems = value)
                                            updates.add("library" to value)
                                        },
                                        onMaxCreationItemsChanged = { value ->
                                            history = history.copy(maxCreationItems = value)
                                            updates.add("creation" to value)
                                        },
                                        onDeleteItem = {},
                                        mediaProofForOpen = { null },
                                        onClearItems = {},
                                    ),
                                    transcriptState = transcripts,
                                    onTranscriptLimitChanged = { value ->
                                        transcripts.value = transcripts.value.copy(transcriptLimit = value)
                                        updates.add("transcripts" to value)
                                    },
                                    onDownloadedToolsClick = { toolOpens++ },
                                )
                            }
                        }
                    }
                }
            }
        }
        val button = compose.onNodeWithText(labels.button)
        val tools = compose.onNodeWithText(locale.shellDownloadedToolsLabel)
        val title = compose.onNodeWithText(labels.title)
        val close = compose.onNodeWithContentDescription(locale.closeLabel)
        val library = compose.onNodeWithContentDescription(locale.historyTitle)
        val creation = compose.onNodeWithContentDescription(labels.creationLimit)
        val transcript = compose.onNodeWithContentDescription(transcriptLabel)
        transcript.assertDoesNotExist()
        library.assertDoesNotExist()
        title.assertDoesNotExist()
        compose.onNode(isDialog()).assertDoesNotExist()
        button.performScrollTo().assertIsDisplayed()
        tools.assertIsDisplayed()
        capture("shortcuts-$code", shortcuts = true)
        for (name in listOf(labels.button, locale.shellDownloadedToolsLabel)) {
            val results = mutableListOf<TextLayoutResult>()
            compose.onNodeWithText(name, useUnmergedTree = true)
                .performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(results) }
            val layout = results.single()
            val lines = (0 until layout.lineCount).map {
                listOf(layout.getLineLeft(it), layout.getLineRight(it), layout.getLineBottom(it), layout.getLineEnd(it))
            }
            assertFalse(
                "$name ${layout.size} $lines width=${layout.didOverflowWidth} height=${layout.didOverflowHeight}",
                layout.hasVisualOverflow,
            )
        }
        val left = tools.fetchSemanticsNode().boundsInRoot
        val right = button.fetchSemanticsNode().boundsInRoot
        check(left.right <= right.left && kotlin.math.abs(left.height - right.height) <= 1f) {
            "Settings shortcut bounds $left and $right"
        }
        tools.performClick()
        compose.runOnIdle { assertEquals(1, toolOpens) }
        title.assertDoesNotExist()
        button.performClick()
        compose.onNode(isDialog()).assertIsDisplayed()
        title.assertIsDisplayed()
        close.assertIsDisplayed()
        compose.waitUntil(timeoutMillis = 15_000) {
            compose.onAllNodesWithText(labels.refresh).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithText(labels.partial).assertDoesNotExist()
        compose.onNodeWithText(labels.limitNote).assertExists()
        compose.onNodeWithText(labels.transcriptHint.replace("{gummy}", locale.appTranslationGummyTitle)).assertExists()
        capture("storage-$code", dialog = true)
        library.assertIsDisplayed()
        val viewport = compose.onNode(isDialog()).fetchSemanticsNode().boundsInRoot
        if (viewport.height >= viewport.width) {
            creation.assertIsDisplayed()
        }
        creation.performScrollTo().assertIsDisplayed()
        transcript.performScrollTo().assertIsDisplayed()
        library.performScrollTo().assertHeightIsAtLeast(48.dp).performTouchInput {
            down(percentOffset(.6f, .5f))
            moveTo(percentOffset(.08f, .5f))
            cancel()
        }
        compose.runOnIdle { assertEquals(emptyList<Pair<String, Int>>(), updates) }
        library.performTouchInput {
            down(percentOffset(.6f, .5f))
            moveTo(percentOffset(.2f, .5f))
        }
        compose.runOnIdle { history = history.copy(maxItems = 70) }
        library.performTouchInput {
            moveTo(percentOffset(.45f, .5f))
            up()
        }
        compose.runOnIdle {
            assertEquals(emptyList<Pair<String, Int>>(), updates)
            history = history.copy(maxItems = 50)
        }
        library.performScrollTo().performTouchInput {
            // Start outside the visible thumb, inside the full touch area.
            down(percentOffset(.6f, .15f))
            moveTo(percentOffset(.08f, .15f))
        }
        val draft = library.fetchSemanticsNode().config[SemanticsProperties.ProgressBarRangeInfo].current
        check(draft >= 10f && draft < 50f) { "Expected a live value during drag, got $draft" }
        compose.runOnIdle {
            assertEquals(50, history.maxItems)
            assertEquals(emptyList<Pair<String, Int>>(), updates)
        }
        library.performTouchInput {
            moveTo(percentOffset(.16f, .5f))
            up()
        }
        compose.runOnIdle {
            assertEquals(1, updates.size)
            assertEquals("library", updates.single().first)
            check(history.maxItems in 10 until 50)
            updates.clear()
        }
        library.performSemanticsAction(SemanticsActions.SetProgress) { it(25f) }
        creation.performScrollTo().performSemanticsAction(SemanticsActions.SetProgress) { it(100f) }
        transcript.performScrollTo().performSemanticsAction(SemanticsActions.SetProgress) { it(20f) }
        compose.runOnIdle {
            assertEquals(listOf("library" to 25, "creation" to 100, "transcripts" to 20), updates)
            assertEquals(25, history.maxItems)
            assertEquals(100, history.maxCreationItems)
            assertEquals(20, transcripts.value.transcriptLimit)
        }
        capture("limit-$code", dialog = true)
        compose.onNodeWithText(labels.refresh).performScrollTo().assertIsDisplayed().performClick()
        title.assertIsDisplayed()
        close.assertIsDisplayed().performClick()
        library.assertDoesNotExist()
        title.assertDoesNotExist()
        button.assertIsDisplayed()
        compose.runOnIdle { assertEquals(3, updates.size) }
        compose.runOnIdle { history = history.copy(storageUnavailable = true) }
        button.performClick()
        compose.onNodeWithText(locale.historyStorageChanged).assertIsDisplayed()
        library.assertDoesNotExist()
        creation.assertDoesNotExist()
        transcript.performScrollTo().assertIsDisplayed()
        compose.runOnIdle {
            history = history.copy(storageUnavailable = false)
            transcripts.value = transcripts.value.copy(transcriptReadFailed = true)
        }
        transcript.assertDoesNotExist()
        compose.onNodeWithText(locale.transcriptLoadFailed).performScrollTo().assertIsDisplayed()
        compose.onNodeWithText(locale.historyLoadFailed).assertDoesNotExist()
        compose.onNodeWithText(labels.transcriptHint.replace("{gummy}", locale.appTranslationGummyTitle)).assertDoesNotExist()
        compose.runOnIdle {
            transcripts.value = transcripts.value.copy(transcriptReadFailed = false, transcriptWriteFailed = true)
        }
        compose.onNodeWithText(locale.transcriptWriteFailed).performScrollTo().assertIsDisplayed()
        compose.onNodeWithText(locale.historyWriteFailed).assertDoesNotExist()
        transcript.performScrollTo().assertIsDisplayed()
        library.performScrollTo().assertIsDisplayed()
        creation.performScrollTo().assertIsDisplayed()
        pressBack()
        title.assertDoesNotExist()
        button.assertIsDisplayed()
        button.performClick()
        compose.waitUntil(timeoutMillis = 15_000) {
            compose.onAllNodesWithText(labels.manageTools).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithText(labels.manageTools).performScrollTo().assertIsDisplayed().performClick()
        title.assertDoesNotExist()
        button.assertIsDisplayed()
        compose.runOnIdle {
            assertEquals(3, updates.size)
            assertEquals(2, toolOpens)
        }
    }

    private fun capture(name: String, dialog: Boolean = false, shortcuts: Boolean = false) {
        if (InstrumentationRegistry.getArguments().getString("captureStorage") != "1") return
        val node = when {
            dialog -> compose.onNode(isDialog())
            shortcuts -> compose.onNodeWithTag("storage-actions")
            else -> compose.onRoot()
        }
        val image = node.captureToImage().asAndroidBitmap()
        val file = File(compose.activity.cacheDir, "$name.png")
        file.outputStream().use { check(image.compress(Bitmap.CompressFormat.PNG, 100, it)) }
    }
}
