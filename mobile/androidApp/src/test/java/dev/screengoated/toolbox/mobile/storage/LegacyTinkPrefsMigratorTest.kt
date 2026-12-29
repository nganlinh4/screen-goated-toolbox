package dev.screengoated.toolbox.mobile.storage

import android.content.SharedPreferences
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.security.GeneralSecurityException
import java.security.SecureRandom
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class LegacyTinkPrefsMigratorTest {
    @Test
    fun `RFC 5297 Appendix A1 AES-SIV test vector matches byte-for-byte`() {
        val key = hex(
            "fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0" +
                "f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff",
        )
        val ad = hex("101112131415161718191a1b1c1d1e1f2021222324252627")
        val plaintext = hex("112233445566778899aabbccddee")
        val expected = hex(
            "85632d07c6e8f37f950acd320a2ecc93" +
                "40c02b9690c4dc04daef7f6afe5c",
        )

        val actual = LegacyTinkPrefsMigrator.AesSiv.encrypt(key, plaintext, listOf(ad))
        assertEquals(expected.toHex(), actual.toHex())
        val decrypted = LegacyTinkPrefsMigrator.AesSiv.decrypt(key, actual, listOf(ad))
        assertEquals(plaintext.toHex(), decrypted.toHex())

        val tampered = actual.copyOf().apply { this[0] = (this[0].toInt() xor 1).toByte() }
        assertThrows(GeneralSecurityException::class.java) {
            LegacyTinkPrefsMigrator.AesSiv.decrypt(key, tampered, listOf(ad))
        }

        // Cross-check 512-bit AES-256-SIV (Tink's exact key size) with >=16-byte plaintext.
        val key512 = ByteArray(64) { it.toByte() }
        val ad512 = "sgt_secure_settings".toByteArray(StandardCharsets.UTF_8)
        val pt512 = "gemini_api_key_long_name".toByteArray(StandardCharsets.UTF_8)
        val expected512 = hex(
            "6e8a70860a0be8e347b2c18dad487fb3" +
                "63af07caf721401062d90c8f0b39c771776ba30af77d2ef9",
        )
        assertEquals(
            expected512.toHex(),
            LegacyTinkPrefsMigrator.AesSiv.encrypt(key512, pt512, listOf(ad512)).toHex(),
        )
        assertEquals(
            pt512.toHex(),
            LegacyTinkPrefsMigrator.AesSiv.decrypt(key512, expected512, listOf(ad512)).toHex(),
        )
    }

    @Test
    fun `legacy Tink encrypted prefs migrate cleanly to Keystore v1 without data loss`() {
        val masterKey = SecretKeySpec(ByteArray(32) { (it + 7).toByte() }, "AES")
        val sivKey = ByteArray(64) { (it + 31).toByte() }
        val gcmKey = ByteArray(32) { (it + 91).toByte() }
        val sivKeyId = 0x11223344
        val gcmKeyId = 0x55667788

        val rawBacking = InMemorySharedPreferences()
        rawBacking.edit()
            .putString(
                "__androidx_security_crypto_encrypted_prefs_key_keyset__",
                wrapTinkKeyset(masterKey, sivKeyId, sivKey).toHex(),
            )
            .putString(
                "__androidx_security_crypto_encrypted_prefs_value_keyset__",
                wrapTinkKeyset(masterKey, gcmKeyId, gcmKey).toHex(),
            )
            .putString(
                tinkEncryptKey(sivKey, sivKeyId, SECURE_SETTINGS_PREFS_NAME, "gemini_api_key"),
                tinkEncryptValue(gcmKey, gcmKeyId, "gemini_api_key", encodeLegacyString("AIza-test-secret")),
            )
            .putString(
                tinkEncryptKey(sivKey, sivKeyId, SECURE_SETTINGS_PREFS_NAME, "realtime_tts_speed"),
                tinkEncryptValue(gcmKey, gcmKeyId, "realtime_tts_speed", encodeLegacyInt(125)),
            )
            .putString(
                tinkEncryptKey(sivKey, sivKeyId, SECURE_SETTINGS_PREFS_NAME, "realtime_tts_enabled"),
                tinkEncryptValue(gcmKey, gcmKeyId, "realtime_tts_enabled", encodeLegacyBool(true)),
            )
            .commit()

        val migrated = KeystoreEncryptedPreferences.openWithDelegate(
            SECURE_SETTINGS_PREFS_NAME,
            rawBacking,
            masterKey,
        )

        assertEquals("AIza-test-secret", migrated.getString("gemini_api_key", null))
        assertEquals(125, migrated.getInt("realtime_tts_speed", 0))
        assertTrue(migrated.getBoolean("realtime_tts_enabled", false))
        assertFalse(LegacyTinkPrefsMigrator.isLegacyTinkStore(rawBacking.all))
        assertEquals(
            KeystoreEncryptedPreferences.FORMAT_MARKER_VALUE,
            rawBacking.getString(KeystoreEncryptedPreferences.FORMAT_MARKER_KEY, null),
        )

        // Subsequent reads/writes on reopened v1 store work directly with Keystore AES-GCM.
        val reopened = KeystoreEncryptedPreferences.openWithDelegate(
            SECURE_SETTINGS_PREFS_NAME,
            rawBacking,
            masterKey,
        )
        reopened.edit()
            .putString("groq_api_key", "gsk-secret")
            .putBoolean("realtime_tts_enabled", false)
            .remove("gemini_api_key")
            .commit()
        assertNull(reopened.getString("gemini_api_key", null))
        assertEquals("gsk-secret", reopened.getString("groq_api_key", null))
        assertFalse(reopened.getBoolean("realtime_tts_enabled", true))
    }

    @Test
    fun `tampered legacy Tink entry fails closed without mutating raw backing store`() {
        val masterKey = SecretKeySpec(ByteArray(32) { (it + 3).toByte() }, "AES")
        val sivKey = ByteArray(64) { (it + 19).toByte() }
        val gcmKey = ByteArray(32) { (it + 51).toByte() }
        val rawBacking = InMemorySharedPreferences()
        rawBacking.edit()
            .putString(
                "__androidx_security_crypto_encrypted_prefs_key_keyset__",
                wrapTinkKeyset(masterKey, 1, sivKey).toHex(),
            )
            .putString(
                "__androidx_security_crypto_encrypted_prefs_value_keyset__",
                wrapTinkKeyset(masterKey, 2, gcmKey).toHex(),
            )
            .putString(
                tinkEncryptKey(sivKey, 1, SECURE_SETTINGS_PREFS_NAME, "gemini_api_key"),
                Base64.getEncoder().encodeToString(ByteArray(40) { 0x5A }),
            )
            .commit()
        val beforeSnapshot = LinkedHashMap(rawBacking.all)

        assertThrows(GeneralSecurityException::class.java) {
            KeystoreEncryptedPreferences.openWithDelegate(
                SECURE_SETTINGS_PREFS_NAME,
                rawBacking,
                masterKey,
            )
        }
        assertEquals(beforeSnapshot, rawBacking.all)
    }

    private fun wrapTinkKeyset(masterKey: SecretKeySpec, keyId: Int, rawKey: ByteArray): ByteArray {
        val innerKey = protoBytes(2, rawKey)
        val keyData = protoBytes(2, innerKey)
        val keyEntry = ByteArrayOutputStream().apply {
            write(protoBytes(1, keyData))
            write(protoVarint(2, 1)) // ENABLED
            write(protoVarint(3, keyId.toLong() and 0xFFFFFFFFL))
            write(protoVarint(4, 1)) // TINK
        }.toByteArray()
        val keyset = ByteArrayOutputStream().apply {
            write(protoVarint(1, keyId.toLong() and 0xFFFFFFFFL))
            write(protoBytes(2, keyEntry))
        }.toByteArray()

        val iv = ByteArray(12).also { SecureRandom().nextBytes(it) }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, masterKey, GCMParameterSpec(128, iv))
        val wrapped = iv + cipher.doFinal(keyset)
        return protoBytes(2, wrapped)
    }

    private fun tinkEncryptKey(sivKey: ByteArray, keyId: Int, prefName: String, key: String): String {
        val ct = LegacyTinkPrefsMigrator.AesSiv.encrypt(
            sivKey,
            key.toByteArray(StandardCharsets.UTF_8),
            listOf(prefName.toByteArray(StandardCharsets.UTF_8)),
        )
        return Base64.getEncoder().encodeToString(tinkPrefix(keyId) + ct)
    }

    private fun tinkEncryptValue(gcmKey: ByteArray, keyId: Int, key: String, plaintext: ByteArray): String {
        val iv = ByteArray(12).also { SecureRandom().nextBytes(it) }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, SecretKeySpec(gcmKey, "AES"), GCMParameterSpec(128, iv))
        cipher.updateAAD(key.toByteArray(StandardCharsets.UTF_8))
        val ct = cipher.doFinal(plaintext)
        return Base64.getEncoder().encodeToString(tinkPrefix(keyId) + iv + ct)
    }

    private fun tinkPrefix(keyId: Int): ByteArray = byteArrayOf(
        0x01,
        ((keyId ushr 24) and 0xFF).toByte(),
        ((keyId ushr 16) and 0xFF).toByte(),
        ((keyId ushr 8) and 0xFF).toByte(),
        (keyId and 0xFF).toByte(),
    )

    private fun encodeLegacyString(value: String): ByteArray {
        val utf8 = value.toByteArray(StandardCharsets.UTF_8)
        return ByteBuffer.allocate(8 + utf8.size).putInt(0).putInt(utf8.size).put(utf8).array()
    }

    private fun encodeLegacyInt(value: Int): ByteArray =
        ByteBuffer.allocate(8).putInt(2).putInt(value).array()

    private fun encodeLegacyBool(value: Boolean): ByteArray =
        ByteBuffer.allocate(5).putInt(5).put(if (value) 1 else 0).array()

    private fun protoVarint(fieldNumber: Int, value: Long): ByteArray {
        val out = ByteArrayOutputStream()
        writeVarint(out, ((fieldNumber shl 3) or 0).toLong())
        writeVarint(out, value)
        return out.toByteArray()
    }

    private fun protoBytes(fieldNumber: Int, value: ByteArray): ByteArray {
        val out = ByteArrayOutputStream()
        writeVarint(out, ((fieldNumber shl 3) or 2).toLong())
        writeVarint(out, value.size.toLong())
        out.write(value)
        return out.toByteArray()
    }

    private fun writeVarint(out: ByteArrayOutputStream, value: Long) {
        var v = value
        while (true) {
            if ((v and 0x7FL.inv()) == 0L) {
                out.write(v.toInt())
                return
            }
            out.write(((v.toInt() and 0x7F) or 0x80))
            v = v ushr 7
        }
    }

    private fun hex(s: String): ByteArray =
        ByteArray(s.length / 2) { i -> s.substring(i * 2, i * 2 + 2).toInt(16).toByte() }

    private fun ByteArray.toHex(): String = joinToString("") { "%02x".format(it) }

    private class InMemorySharedPreferences : SharedPreferences {
        private val data = LinkedHashMap<String, Any?>()

        override fun getAll(): MutableMap<String, *> = LinkedHashMap(data)
        override fun getString(key: String, defValue: String?): String? = data[key] as? String ?: defValue
        @Suppress("UNCHECKED_CAST")
        override fun getStringSet(key: String, defValues: MutableSet<String>?): MutableSet<String>? =
            data[key] as? MutableSet<String> ?: defValues
        override fun getInt(key: String, defValue: Int): Int = data[key] as? Int ?: defValue
        override fun getLong(key: String, defValue: Long): Long = data[key] as? Long ?: defValue
        override fun getFloat(key: String, defValue: Float): Float = data[key] as? Float ?: defValue
        override fun getBoolean(key: String, defValue: Boolean): Boolean = data[key] as? Boolean ?: defValue
        override fun contains(key: String): Boolean = data.containsKey(key)
        override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
            private var clearAll = false
            private val updates = LinkedHashMap<String, Any?>()
            private val removals = HashSet<String>()
            override fun putString(key: String, value: String?) = apply { updates[key] = value }
            override fun putStringSet(key: String, values: MutableSet<String>?) = apply { updates[key] = values }
            override fun putInt(key: String, value: Int) = apply { updates[key] = value }
            override fun putLong(key: String, value: Long) = apply { updates[key] = value }
            override fun putFloat(key: String, value: Float) = apply { updates[key] = value }
            override fun putBoolean(key: String, value: Boolean) = apply { updates[key] = value }
            override fun remove(key: String) = apply { removals.add(key); updates.remove(key) }
            override fun clear() = apply { clearAll = true; updates.clear(); removals.clear() }
            override fun commit(): Boolean {
                if (clearAll) data.clear()
                removals.forEach(data::remove)
                for ((k, v) in updates) {
                    if (v == null) data.remove(k) else data[k] = v
                }
                return true
            }
            override fun apply() { commit() }
        }
        override fun registerOnSharedPreferenceChangeListener(
            listener: SharedPreferences.OnSharedPreferenceChangeListener?,
        ) = Unit
        override fun unregisterOnSharedPreferenceChangeListener(
            listener: SharedPreferences.OnSharedPreferenceChangeListener?,
        ) = Unit
    }
}
