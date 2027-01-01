package dev.screengoated.toolbox.mobile.componentupdate

import android.content.Context
import dev.screengoated.toolbox.mobile.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import org.json.JSONObject

internal data class ComponentUpdatePolicy(
    val mode: String,
    val checkHours: Long,
    val group: String,
)

internal data class ComponentCatalogCandidate(
    val name: String,
    val catalog: ByteArray,
    val signature: ByteArray,
    val verified: VerifiedComponentCatalog,
)

internal object ComponentUpdateCatalog {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val refreshLock = Any()
    private val activeLock = Any()
    @Volatile private var application: Context? = null
    @Volatile private var cacheLoaded = false
    @Volatile private var newest: VerifiedComponentCatalog? = null

    /** Cheap, so a launch can call it: the cached catalog is verified by whoever needs it first. */
    fun attach(context: Context) {
        application = requireNotNull(context.applicationContext)
    }

    /** The catalog in use. Never waits for a refresh, which holds only [refreshLock]. */
    private fun active(): VerifiedComponentCatalog? {
        if (!cacheLoaded) {
            synchronized(activeLock) {
                val context = application
                if (!cacheLoaded && context != null) {
                    val cached = runCatching { ComponentUpdateCache.loadHighest(context) }
                    cached.getOrNull()?.let(::activate)
                    cacheLoaded = cached.isSuccess
                }
            }
        }
        return newest
    }

    fun refreshInBackground(context: Context) {
        attach(context)
        scope.launch {
            runCatching {
                if (!ComponentUpdateCache.checkedRecently(context)) refreshNow(context)
            }.onFailure { android.util.Log.i("SGT-Components", "Catalog refresh skipped", it) }
        }
    }

    /** Whether a newer catalog became active. */
    fun refreshNow(context: Context): Boolean = synchronized(refreshLock) {
        attach(context)
        val candidate = ComponentUpdateNetwork.fetchHighest(
            context = context,
            minimumSequence = active()?.let { it.sequence + 1 } ?: BuildConfig.CATALOG_SEQUENCE,
            hostVersion = BuildConfig.VERSION_NAME,
        )
        if (candidate != null) {
            ComponentUpdateCache.store(context, candidate.name, candidate.catalog, candidate.signature)
            activate(candidate.verified)
        }
        ComponentUpdateCache.markChecked(context)
        candidate != null
    }

    fun contract(name: String, platforms: Set<String>): JSONObject? {
        val catalog = active() ?: return null
        val contracts = catalog.root.getJSONArray("contracts")
        for (index in 0 until contracts.length()) {
            val contract = contracts.getJSONObject(index)
            if (contract.getString("name") == name &&
                contract.getString("platform") in platforms
            ) {
                return JSONObject(contract.getJSONObject("delivery").toString())
            }
        }
        return null
    }

    fun policy(id: String): ComponentUpdatePolicy? {
        val policies = active()?.root?.getJSONArray("policies") ?: return null
        for (index in 0 until policies.length()) {
            val policy = policies.getJSONObject(index)
            if (policy.getString("id") == id) {
                return ComponentUpdatePolicy(
                    mode = policy.getString("mode"),
                    checkHours = policy.getLong("checkHours"),
                    group = policy.getString("group"),
                )
            }
        }
        return null
    }

    private fun activate(candidate: VerifiedComponentCatalog) {
        synchronized(activeLock) {
            if (candidate.sequence > (newest?.sequence ?: Long.MIN_VALUE)) newest = candidate
        }
    }
}
