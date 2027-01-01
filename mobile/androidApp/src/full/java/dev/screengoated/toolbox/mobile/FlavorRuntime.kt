package dev.screengoated.toolbox.mobile

import android.content.Context
import dev.screengoated.toolbox.mobile.service.dj.LiveMusicDelivery

internal fun installFlavorRuntime(context: Context) = Unit

/** Frees the room of downloads that only this version of the app has and that nobody came back for. */
internal fun tidyFlavorStorage(context: Context) = LiveMusicDelivery.tidySoon(context)
