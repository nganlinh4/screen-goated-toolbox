package dev.screengoated.toolbox.mobile.storage

import android.content.SharedPreferences
import java.nio.charset.StandardCharsets
import java.security.GeneralSecurityException
import java.security.SecureRandom
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Encrypts entries with one data key, which the Android Keystore master key protects.
 *
 * Every use of the master key is a call into the phone's security chip and takes several
 * milliseconds, so it unlocks the data key once per process instead of each entry.
 * Entries the master key encrypted itself, before the data key existed, stay readable.
 */
internal class SecureEntryCipher(
    private val prefName: String,
    private val delegate: SharedPreferences,
    private val masterKey: SecretKey,
) {
    private val dataKey: SecretKey by lazy(::loadOrCreateDataKey)

    fun usesDataKey(stored: String): Boolean = stored.startsWith(DATA_KEY_PREFIX)

    fun encrypt(key: String, payload: ByteArray): String =
        DATA_KEY_PREFIX + seal(dataKey, key, payload)

    fun encryptWithMasterKey(key: String, payload: ByteArray): String = seal(masterKey, key, payload)

    fun decrypt(key: String, stored: String): ByteArray =
        if (usesDataKey(stored)) {
            open(dataKey, key, stored.substring(DATA_KEY_PREFIX.length))
        } else {
            open(masterKey, key, stored)
        }

    private fun loadOrCreateDataKey(): SecretKey {
        val wrapped = delegate.getString(DATA_KEY_ENTRY, null)
        if (wrapped != null) {
            val bytes = open(masterKey, DATA_KEY_ENTRY, wrapped)
            if (bytes.size != DATA_KEY_BYTES) throw GeneralSecurityException("Invalid secure-store data key")
            return SecretKeySpec(bytes, "AES")
        }
        if (delegate.all.values.any { it is String && usesDataKey(it) }) {
            throw GeneralSecurityException("Secure-store data key is missing")
        }
        val bytes = ByteArray(DATA_KEY_BYTES).also(SecureRandom()::nextBytes)
        val entry = seal(masterKey, DATA_KEY_ENTRY, bytes)
        check(delegate.edit().putString(DATA_KEY_ENTRY, entry).commit()) {
            "Failed to save the secure-store data key"
        }
        return SecretKeySpec(bytes, "AES")
    }

    private fun aadFor(key: String): ByteArray =
        "$prefName\u0000$key".toByteArray(StandardCharsets.UTF_8)

    private fun seal(secret: SecretKey, key: String, payload: ByteArray): String {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, secret)
        cipher.updateAAD(aadFor(key))
        val iv = cipher.iv
        require(iv.size == GCM_IV_LEN) { "Unexpected AES-GCM IV length ${iv.size}" }
        return Base64.getEncoder().encodeToString(iv + cipher.doFinal(payload))
    }

    private fun open(secret: SecretKey, key: String, encoded: String): ByteArray {
        val combined = Base64.getDecoder().decode(encoded)
        if (combined.size < GCM_IV_LEN + GCM_TAG_BITS / 8) {
            throw GeneralSecurityException("Truncated encrypted preference entry")
        }
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, secret, GCMParameterSpec(GCM_TAG_BITS, combined, 0, GCM_IV_LEN))
        cipher.updateAAD(aadFor(key))
        return cipher.doFinal(combined, GCM_IV_LEN, combined.size - GCM_IV_LEN)
    }

    companion object {
        internal const val DATA_KEY_ENTRY = "__sgt_keystore_prefs_data_key__"

        /** Not Base64, so an entry encrypted by the master key can never start with it. */
        private const val DATA_KEY_PREFIX = "k1:"
        private const val DATA_KEY_BYTES = 32
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_IV_LEN = 12
        private const val GCM_TAG_BITS = 128
    }
}
