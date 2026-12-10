package dev.screengoated.toolbox.mobile.phonecontrol.tools

import android.content.Context
import java.io.File
import java.util.Locale

/**
 * Storage that belongs to SGT itself: internal data, caches and the
 * app-specific external directories. Phone-control logs, memory and cached
 * artifacts live here, so a model-chosen resource launch must never grant
 * another app read access to it.
 */
internal fun appPrivateStorageRoots(context: Context): List<File> = buildList {
    add(context.dataDir)
    add(context.filesDir)
    add(context.cacheDir)
    add(context.noBackupFilesDir)
    add(context.codeCacheDir)
    context.externalCacheDirs.filterNotNull().forEach(::add)
    context.getExternalFilesDirs(null).filterNotNull().forEach(::add)
}

internal fun File.isWithinAnyRoot(roots: List<File>): Boolean = roots.any { root -> isWithin(root) }

internal fun File.isWithin(root: File): Boolean = runCatching {
    val candidatePath = canonicalFile.toPath()
    val rootPath = root.canonicalFile.toPath()
    candidatePath == rootPath || candidatePath.startsWith(rootPath)
}.getOrDefault(false)

/**
 * The provider authority the framework resolves for a content URI. Like
 * ContentProvider.getAuthorityWithoutUserId, it drops any `userId@` prefix, so
 * `0@<authority>` names the same provider as `<authority>`.
 */
internal fun providerAuthority(authority: String?): String? =
    authority?.substringAfterLast('@')?.trim()?.takeIf(String::isNotEmpty)

/** True when a content URI authority, for any user, names one of SGT's own providers. */
internal fun isOwnContentAuthority(authority: String?, packageName: String): Boolean {
    val value = providerAuthority(authority)?.lowercase(Locale.ROOT) ?: return false
    val owner = packageName.lowercase(Locale.ROOT)
    return value == owner || value.startsWith("$owner.")
}

/**
 * True when a content URI authority names a provider SGT serves: by naming rule,
 * or because the package manager resolves it to SGT, which also covers providers
 * merged from libraries under other authorities.
 */
internal fun Context.ownsContentAuthority(authority: String?): Boolean {
    if (isOwnContentAuthority(authority, packageName)) return true
    val name = providerAuthority(authority) ?: return false
    return runCatching { packageManager.resolveContentProvider(name, 0)?.packageName == packageName }
        .getOrDefault(false)
}
