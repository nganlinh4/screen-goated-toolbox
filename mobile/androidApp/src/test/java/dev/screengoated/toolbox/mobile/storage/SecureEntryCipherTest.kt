package dev.screengoated.toolbox.mobile.storage

import java.security.GeneralSecurityException
import javax.crypto.SecretKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class SecureEntryCipherTest {
    private val backing = InMemorySharedPreferences()
    private val masterKey = CountingKey()

    @Test
    fun `reading every setting uses the hardware key once`() {
        open().edit().apply { repeat(17) { putString("setting-$it", "value-$it") } }.commit()

        val reopened = open()
        masterKey.uses = 0
        repeat(17) { assertEquals("value-$it", reopened.getString("setting-$it", null)) }

        assertEquals(1, masterKey.uses)
    }

    @Test
    fun `entries from before the data key stay readable and move to it`() {
        val older = SecureEntryCipher(NAME, backing, masterKey)
        val current = open()
        current.edit().putString("groq_api_key", "placeholder").commit()
        val entry = backing.all.keys.single { !it.startsWith("__") }
        val payload = byteArrayOf(1) + "gsk-secret".toByteArray()
        backing.edit().remove(SecureEntryCipher.DATA_KEY_ENTRY)
            .putString(entry, older.encryptWithMasterKey("groq_api_key", payload)).commit()

        assertEquals("gsk-secret", open().getString("groq_api_key", null))
        assertTrue(older.usesDataKey(checkNotNull(backing.getString(entry, null))))
        assertEquals("gsk-secret", open().getString("groq_api_key", null))
    }

    @Test
    fun `clearing keeps the data key that later entries depend on`() {
        val store = open()
        store.edit().putString("first", "one").commit()
        store.edit().clear().putString("second", "two").commit()

        assertNotNull(backing.getString(SecureEntryCipher.DATA_KEY_ENTRY, null))
        assertEquals(null, open().getString("first", null))
        assertEquals("two", open().getString("second", null))
    }

    @Test
    fun `a missing data key fails closed instead of being replaced`() {
        open().edit().putString("gemini_api_key", "secret").commit()
        backing.edit().remove(SecureEntryCipher.DATA_KEY_ENTRY).commit()
        val before = LinkedHashMap(backing.all)

        assertThrows(GeneralSecurityException::class.java) { open().getString("gemini_api_key", null) }
        assertThrows(GeneralSecurityException::class.java) { open().edit().putString("other", "value") }
        assertEquals(before, backing.all)
    }

    @Test
    fun `an entry copied under another name is rejected`() {
        val store = open()
        store.edit().putString("a", "secret").commit()
        val first = backing.all.keys.single { !it.startsWith("__") }
        store.edit().putString("b", "other").commit()
        val second = backing.all.keys.single { !it.startsWith("__") && it != first }
        backing.edit().putString(second, backing.getString(first, null)).commit()

        assertThrows(GeneralSecurityException::class.java) { open().getString("b", null) }
    }

    private fun open() = KeystoreEncryptedPreferences.openWithDelegate(NAME, backing, masterKey)

    /** The software cipher reads the key bytes once for each operation. */
    private class CountingKey : SecretKey {
        var uses = 0
        override fun getAlgorithm() = "AES"
        override fun getFormat() = "RAW"
        override fun getEncoded(): ByteArray { uses++; return ByteArray(32) { (it + 7).toByte() } }
    }

    private companion object {
        const val NAME = "sgt_mobile_secure"
    }
}
