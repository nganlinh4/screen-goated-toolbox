package dev.screengoated.toolbox.mobile.storage

import dev.screengoated.toolbox.mobile.ui.i18n.MobileLocaleText
import java.io.File
import java.util.concurrent.CancellationException
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class AppStorageUsageTest {
    @get:Rule val folder = TemporaryFolder()

    private fun put(parent: File, path: String, bytes: Int) {
        val file = File(parent, path)
        file.parentFile?.mkdirs()
        file.writeBytes(ByteArray(bytes))
    }

    @Test
    fun categoriesAreDisjointAndExportsNeverContribute() {
        val app = folder.newFolder()
        val external = folder.newFolder()
        put(app, "files/creation/library/item", 120)
        put(app, "files/creation/runtime/tool", 7)
        put(app, "files/ui-assets/fonts/font", 2)
        put(app, "files/youtubedl-android/runtime", 4)
        put(app, "files/help-assistant/index-v1.cache", 5)
        put(app, "no_backup/ui-assets/manifest", 1)
        put(app, "cache/creation/previews/preview", 11)
        put(app, "code_cache/art", 6)
        put(app, "app_webview/Default/Cache/data", 91)
        put(app, "app_webview_secondary/IndexedDB/data", 23)
        put(app, "files/history/database", 1)
        put(external, "history/media/audio", 21)
        put(external, "phone-control-diagnostics/session", 32)
        put(app, "files/unrecognized", 13)
        put(external, "Download/SGT/video", 400)
        put(external, "Documents/other", 420)
        val result = measureStorage(app, external)
        assertFalse(result.partial)
        assertEquals(
            listOf(
                StorageGroup.CREATION to 120L, StorageGroup.BROWSER to 114L,
                StorageGroup.DIAGNOSTICS to 32L, StorageGroup.LIBRARY to 22L,
                StorageGroup.TOOLS to 19L, StorageGroup.CACHE to 17L,
                StorageGroup.OTHER to 13L,
            ),
            result.groups,
        )
        assertEquals(337L, result.total)
        put(app, "files/history/database", 4)
        assertEquals(340L, measureStorage(app, external).total)
        assertEquals(400, File(external, "Download/SGT/video").length())
    }

    @Test
    fun absentOptionalFoldersAreEmptyButUnavailableStorageAndInterruptedWalksArePartial() {
        val data = folder.newFolder()
        val external = folder.newFolder()
        assertEquals(StorageUsage(emptyList(), false), measureStorage(data, external))
        put(data, "files/history/item", 12)
        assertTrue(measureStorage(data, null).partial)
        assertTrue(measureStorage(File(data, "missing"), external).partial)
        val limited = measureStorage(data, external, budget = 1)
        assertTrue(limited.partial)
        assertEquals(0L, limited.total)
        assertThrows(CancellationException::class.java) {
            measureStorage(data, external) { throw CancellationException() }
        }
    }

    @Test
    fun historyAndTranscriptPoliciesCommitOnReleaseInSettings() {
        val repo = generateSequence(File("").absoluteFile) { it.parentFile }
            .first { File(it, "parity-fixtures/history-ui/state-machine.json").exists() }
        fun retention(name: String) = JSONObject(File(repo, "parity-fixtures/$name.json").readText())
            .getJSONObject("retention")
        val history = retention("history-ui/state-machine")
        val transcripts = retention("translation-gummy/transcript-persistence")
        for (rule in listOf(history, transcripts)) {
            assertTrue(rule.getBoolean("settingsOnly"))
            assertTrue(rule.getBoolean("commitOnRelease"))
        }
        assertFalse(history.getBoolean("loweringRequiresApply"))
        assertFalse(history.getBoolean("pruneOnSaveFailure"))
    }

    @Test
    fun everyShellLocaleLabelsEachGroupAndAllThreeLimits() {
        val repo = generateSequence(File("").absoluteFile) { it.parentFile }
            .first { File(it, "parity-fixtures/mobile-shell/ui-language-theme.json").exists() }
        val policy = JSONObject(File(repo, "parity-fixtures/mobile-shell/ui-language-theme.json").readText())
            .getJSONObject("storageOverview")
        assertEquals("settingsAction", policy.getString("entryPoint"))
        assertEquals("dialog", policy.getString("presentation"))
        assertFalse(policy.getBoolean("inlinePanel"))
        assertFalse(policy.getBoolean("openByDefault"))
        assertTrue(policy.getBoolean("dismissPreservesSettings"))
        assertTrue(policy.getBoolean("manageToolsReplacesStorage"))
        assertTrue(policy.getBoolean("measureOnDemand"))
        assertFalse(policy.getBoolean("includeExports"))
        val controls = policy.getJSONArray("exclusiveLimitControls")
        assertEquals(listOf("library", "creation", "transcripts"), (0 until controls.length()).map { controls.getString(it) })
        assertTrue(policy.getBoolean("commitOnRelease"))
        assertTrue(policy.getBoolean("liveCountWhileDragging"))
        assertTrue(policy.getBoolean("discardCancelledDrag"))
        assertTrue(policy.getBoolean("measureAfterCleanup"))
        assertTrue(policy.getBoolean("revealControlsOnOpen"))
        assertTrue(policy.getBoolean("validatePrivateRoot"))
        assertTrue(policy.getBoolean("allowSystemAliasAbovePrivateRoot"))
        assertFalse(policy.getBoolean("allowRedirectedAppEntries"))
        val failures = JSONObject(File(repo, "parity-fixtures/translation-gummy/transcript-persistence.json").readText())
            .getJSONObject("failureMessages")
        val locales = listOf("en", "ko", "vi").map { language ->
            val text = MobileLocaleText.forLanguage(language)
            assertEquals(text.shellHistoryLabel, text.historyTitle)
            assertEquals(policy.getJSONObject("transcriptLabels").getString(language), text.transcriptRows)
            assertEquals(failures.getJSONObject(language).getString("load"), text.transcriptLoadFailed)
            assertEquals(failures.getJSONObject(language).getString("write"), text.transcriptWriteFailed)
            text.history.storage.also {
                assertEquals(policy.getJSONObject("buttonLabels").getString(language), it.button)
                assertEquals(policy.getJSONObject("dialogTitles").getString(language), it.title)
                assertEquals(policy.getJSONObject("manageToolsLabels").getString(language), it.manageTools)
                assertEquals(policy.getJSONObject("limitHeadings").getString(language), it.limits)
                assertEquals(policy.getJSONObject("limitNotices").getString(language), it.limitNote)
                assertEquals(policy.getJSONObject("creationLabels").getString(language), it.creationLimit)
                assertTrue(it.button.isNotBlank() && it.button != it.title)
            }
        }
        assertEquals(3, locales.map { it.title }.distinct().size)
        for (locale in locales) {
            assertTrue(locale.transcriptHint.contains("{gummy}"))
            assertTrue(locale.limitNote.isNotBlank())
            val labels = StorageGroup.entries.map(locale::label)
            assertTrue(labels.none { it.isBlank() })
            assertEquals(labels.size, labels.distinct().size)
        }
    }
}
