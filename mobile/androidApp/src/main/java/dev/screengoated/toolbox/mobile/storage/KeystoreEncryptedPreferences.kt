package dev.screengoated.toolbox.mobile.storage

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Log
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.MessageDigest
import java.util.Base64
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

/**
 * Direct Android Keystore AES-256-GCM backed [SharedPreferences].
 *
 * Replaces deprecated `androidx.security:security-crypto-ktx` (Google Tink)
 * while reusing the same `_androidx_security_master_key_` Keystore alias and
 * transparently migrating any legacy Tink `sgt_mobile_secure.xml` on first open.
 */
internal class KeystoreEncryptedPreferences internal constructor(
    private val prefName: String,
    private val delegate: SharedPreferences,
    private val masterKey: SecretKey,
) : SharedPreferences {
    private val entryCipher = SecureEntryCipher(prefName, delegate, masterKey)

    /** Keeps moving an entry to the data key from overwriting a newer value. */
    private val writeLock = Any()

    companion object {
        private const val TAG = "SGTSecureStore"
        internal const val MASTER_KEY_ALIAS = "_androidx_security_master_key_"
        internal const val FORMAT_MARKER_KEY = "__sgt_keystore_prefs_v1__"
        internal const val FORMAT_MARKER_VALUE = "1"

        private const val TYPE_STRING: Byte = 1
        private const val TYPE_INT: Byte = 2
        private const val TYPE_LONG: Byte = 3
        private const val TYPE_FLOAT: Byte = 4
        private const val TYPE_BOOLEAN: Byte = 5
        private const val TYPE_STRING_SET: Byte = 6

        fun open(context: Context, prefName: String, storeExists: Boolean): SharedPreferences {
            val masterKey = getOrCreateMasterKey(storeExists)
            val delegate = context.getSharedPreferences(prefName, Context.MODE_PRIVATE)
            return openWithDelegate(prefName, delegate, masterKey)
        }

        internal fun openWithDelegate(
            prefName: String,
            delegate: SharedPreferences,
            masterKey: SecretKey,
        ): KeystoreEncryptedPreferences {
            val store = KeystoreEncryptedPreferences(prefName, delegate, masterKey)
            store.migrateLegacyIfNeeded()
            return store
        }

        private fun getOrCreateMasterKey(storeExists: Boolean): SecretKey {
            val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            val existing = keyStore.getKey(MASTER_KEY_ALIAS, null) as? SecretKey
            if (existing != null) return existing
            check(!storeExists) { "Existing secure-store key is unavailable" }
            val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            val spec = KeyGenParameterSpec.Builder(
                MASTER_KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
            generator.init(spec)
            return generator.generateKey()
        }
    }

    private fun migrateLegacyIfNeeded() {
        val raw = delegate.all
        if (raw.isEmpty()) {
            check(delegate.edit().putString(FORMAT_MARKER_KEY, FORMAT_MARKER_VALUE).commit()) {
                "Failed to initialize secure store header"
            }
            return
        }
        if (raw[FORMAT_MARKER_KEY] == FORMAT_MARKER_VALUE && !LegacyTinkPrefsMigrator.isLegacyTinkStore(raw)) {
            return
        }
        if (!LegacyTinkPrefsMigrator.isLegacyTinkStore(raw)) {
            throw GeneralSecurityException("Unrecognized secure-store format")
        }
        // Decrypt EVERY legacy Tink entry completely before mutating anything.
        val decrypted = LegacyTinkPrefsMigrator.decryptLegacyEntries(prefName, raw, masterKey)
        // One commit replaces the whole file, so these cannot depend on a data key saved before it.
        val editor = delegate.edit()
        editor.clear()
        editor.putString(FORMAT_MARKER_KEY, FORMAT_MARKER_VALUE)
        for ((key, value) in decrypted) {
            when (value) {
                is LegacyTinkPrefsMigrator.LegacyPrefValue.Str -> {
                    if (value.value != null) {
                        editor.putString(hashKey(key), entryCipher.encryptWithMasterKey(key, encodeString(value.value)))
                    }
                }
                is LegacyTinkPrefsMigrator.LegacyPrefValue.StrSet -> {
                    if (value.value != null) {
                        editor.putString(hashKey(key), entryCipher.encryptWithMasterKey(key, encodeStringSet(value.value)))
                    }
                }
                is LegacyTinkPrefsMigrator.LegacyPrefValue.IntVal ->
                    editor.putString(hashKey(key), entryCipher.encryptWithMasterKey(key, encodeInt(value.value)))
                is LegacyTinkPrefsMigrator.LegacyPrefValue.LongVal ->
                    editor.putString(hashKey(key), entryCipher.encryptWithMasterKey(key, encodeLong(value.value)))
                is LegacyTinkPrefsMigrator.LegacyPrefValue.FloatVal ->
                    editor.putString(hashKey(key), entryCipher.encryptWithMasterKey(key, encodeFloat(value.value)))
                is LegacyTinkPrefsMigrator.LegacyPrefValue.BoolVal ->
                    editor.putString(hashKey(key), entryCipher.encryptWithMasterKey(key, encodeBoolean(value.value)))
            }
        }
        check(editor.commit()) { "Failed to commit migrated secure store" }
    }

    private fun hashKey(key: String): String {
        val digest = MessageDigest.getInstance("SHA-256").apply {
            update(prefName.toByteArray(StandardCharsets.UTF_8))
            update(0)
            update(key.toByteArray(StandardCharsets.UTF_8))
        }.digest()
        return Base64.getUrlEncoder().withoutPadding().encodeToString(digest)
    }

    private fun encryptEntry(key: String, payload: ByteArray): String = entryCipher.encrypt(key, payload)

    private fun decryptEntry(key: String): ByteArray? {
        val name = hashKey(key)
        val stored = delegate.getString(name, null) ?: return null
        val payload = entryCipher.decrypt(key, stored)
        if (!entryCipher.usesDataKey(stored)) moveToDataKey(key, name, stored, payload)
        return payload
    }

    /** An entry that cannot be moved now stays readable and is tried again on its next read. */
    private fun moveToDataKey(key: String, name: String, stored: String, payload: ByteArray) {
        runCatching {
            val moved = entryCipher.encrypt(key, payload)
            synchronized(writeLock) {
                if (delegate.getString(name, null) == stored) {
                    delegate.edit().putString(name, moved).apply()
                }
            }
        }.onFailure { error ->
            Log.w(TAG, "Secure entry kept its earlier encryption: ${error.javaClass.simpleName}")
        }
    }

    private fun encodeString(value: String): ByteArray {
        val utf8 = value.toByteArray(StandardCharsets.UTF_8)
        return ByteArray(1 + utf8.size).also {
            it[0] = TYPE_STRING
            System.arraycopy(utf8, 0, it, 1, utf8.size)
        }
    }

    private fun encodeInt(value: Int): ByteArray =
        ByteBuffer.allocate(5).put(TYPE_INT).putInt(value).array()

    private fun encodeLong(value: Long): ByteArray =
        ByteBuffer.allocate(9).put(TYPE_LONG).putLong(value).array()

    private fun encodeFloat(value: Float): ByteArray =
        ByteBuffer.allocate(5).put(TYPE_FLOAT).putFloat(value).array()

    private fun encodeBoolean(value: Boolean): ByteArray =
        byteArrayOf(TYPE_BOOLEAN, if (value) 1 else 0)

    private fun encodeStringSet(values: Set<String>): ByteArray {
        val encodedItems = values.map { it.toByteArray(StandardCharsets.UTF_8) }
        val total = 1 + encodedItems.sumOf { 4 + it.size }
        val buf = ByteBuffer.allocate(total).put(TYPE_STRING_SET)
        for (item in encodedItems) {
            buf.putInt(item.size).put(item)
        }
        return buf.array()
    }

    override fun getAll(): MutableMap<String, *> = mutableMapOf<String, Any>()

    override fun getString(key: String, defValue: String?): String? {
        val payload = decryptEntry(key) ?: return defValue
        if (payload.isEmpty() || payload[0] != TYPE_STRING) {
            throw SecurityException("Encrypted preference type mismatch for string")
        }
        return String(payload, 1, payload.size - 1, StandardCharsets.UTF_8)
    }

    override fun getStringSet(key: String, defValues: MutableSet<String>?): MutableSet<String>? {
        val payload = decryptEntry(key) ?: return defValues
        if (payload.isEmpty() || payload[0] != TYPE_STRING_SET) {
            throw SecurityException("Encrypted preference type mismatch for string set")
        }
        val buf = ByteBuffer.wrap(payload, 1, payload.size - 1)
        val out = LinkedHashSet<String>()
        while (buf.hasRemaining()) {
            val len = buf.int
            val bytes = ByteArray(len)
            buf.get(bytes)
            out.add(String(bytes, StandardCharsets.UTF_8))
        }
        return out
    }

    override fun getInt(key: String, defValue: Int): Int {
        val payload = decryptEntry(key) ?: return defValue
        if (payload.size != 5 || payload[0] != TYPE_INT) {
            throw SecurityException("Encrypted preference type mismatch for int")
        }
        return ByteBuffer.wrap(payload, 1, 4).int
    }

    override fun getLong(key: String, defValue: Long): Long {
        val payload = decryptEntry(key) ?: return defValue
        if (payload.size != 9 || payload[0] != TYPE_LONG) {
            throw SecurityException("Encrypted preference type mismatch for long")
        }
        return ByteBuffer.wrap(payload, 1, 8).long
    }

    override fun getFloat(key: String, defValue: Float): Float {
        val payload = decryptEntry(key) ?: return defValue
        if (payload.size != 5 || payload[0] != TYPE_FLOAT) {
            throw SecurityException("Encrypted preference type mismatch for float")
        }
        return ByteBuffer.wrap(payload, 1, 4).float
    }

    override fun getBoolean(key: String, defValue: Boolean): Boolean {
        val payload = decryptEntry(key) ?: return defValue
        if (payload.size != 2 || payload[0] != TYPE_BOOLEAN) {
            throw SecurityException("Encrypted preference type mismatch for boolean")
        }
        return payload[1].toInt() != 0
    }

    override fun contains(key: String): Boolean = delegate.contains(hashKey(key))

    override fun edit(): SharedPreferences.Editor = Editor(delegate.edit())

    override fun registerOnSharedPreferenceChangeListener(
        listener: SharedPreferences.OnSharedPreferenceChangeListener?,
    ) {
        if (listener != null) delegate.registerOnSharedPreferenceChangeListener(listener)
    }

    override fun unregisterOnSharedPreferenceChangeListener(
        listener: SharedPreferences.OnSharedPreferenceChangeListener?,
    ) {
        if (listener != null) delegate.unregisterOnSharedPreferenceChangeListener(listener)
    }

    private inner class Editor(
        private val inner: SharedPreferences.Editor,
    ) : SharedPreferences.Editor {
        override fun putString(key: String, value: String?): SharedPreferences.Editor = apply {
            if (value == null) inner.remove(hashKey(key))
            else inner.putString(hashKey(key), encryptEntry(key, encodeString(value)))
        }

        override fun putStringSet(key: String, values: MutableSet<String>?): SharedPreferences.Editor = apply {
            if (values == null) inner.remove(hashKey(key))
            else inner.putString(hashKey(key), encryptEntry(key, encodeStringSet(values)))
        }

        override fun putInt(key: String, value: Int): SharedPreferences.Editor = apply {
            inner.putString(hashKey(key), encryptEntry(key, encodeInt(value)))
        }

        override fun putLong(key: String, value: Long): SharedPreferences.Editor = apply {
            inner.putString(hashKey(key), encryptEntry(key, encodeLong(value)))
        }

        override fun putFloat(key: String, value: Float): SharedPreferences.Editor = apply {
            inner.putString(hashKey(key), encryptEntry(key, encodeFloat(value)))
        }

        override fun putBoolean(key: String, value: Boolean): SharedPreferences.Editor = apply {
            inner.putString(hashKey(key), encryptEntry(key, encodeBoolean(value)))
        }

        override fun remove(key: String): SharedPreferences.Editor = apply {
            inner.remove(hashKey(key))
        }

        override fun clear(): SharedPreferences.Editor = apply {
            inner.clear()
            inner.putString(FORMAT_MARKER_KEY, FORMAT_MARKER_VALUE)
            delegate.getString(SecureEntryCipher.DATA_KEY_ENTRY, null)
                ?.let { inner.putString(SecureEntryCipher.DATA_KEY_ENTRY, it) }
        }

        override fun commit(): Boolean {
            inner.putString(FORMAT_MARKER_KEY, FORMAT_MARKER_VALUE)
            return synchronized(writeLock) { inner.commit() }
        }

        override fun apply() {
            inner.putString(FORMAT_MARKER_KEY, FORMAT_MARKER_VALUE)
            synchronized(writeLock) { inner.apply() }
        }
    }
}
