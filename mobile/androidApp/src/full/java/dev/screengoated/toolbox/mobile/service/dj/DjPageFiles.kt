package dev.screengoated.toolbox.mobile.service.dj

import android.content.Context
import dev.screengoated.toolbox.mobile.uiassets.UiAssetPackContract
import dev.screengoated.toolbox.mobile.uiassets.UiAssetStores
import dev.screengoated.toolbox.mobile.uiassets.VerifiedAssetPackStore
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The page's files, fetched at the first use. They are the same archive that Windows shows. */
internal suspend fun djPageFiles(context: Context): File = withContext(Dispatchers.IO) {
    val contract = djPageContract(context.assets.open(PAGE_CONTRACT).use { it.readBytes() })
    VerifiedAssetPackStore.ensureInstalled(context, UiAssetStores.requireHttpClient(), contract)
}

internal const val PAGE_CONTRACT = "dj/prompt-dj-web-v1.json"

internal fun djPageContract(json: ByteArray): UiAssetPackContract = VerifiedAssetPackStore.parsePackContract(
    manifestBytes = json,
    sectionKey = "promptDj",
    expectedId = "android-prompt-dj-web",
    assetPrefix = "prompt-dj-web",
)
