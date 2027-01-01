package dev.screengoated.toolbox.mobile

import android.content.Context
import com.google.android.play.core.splitcompat.SplitCompat

internal fun installFlavorRuntime(context: Context) {
    SplitCompat.install(context)
}

/** No-op: the Play flavor fetches nothing of its own. */
internal fun tidyFlavorStorage(@Suppress("UNUSED_PARAMETER") context: Context) = Unit
