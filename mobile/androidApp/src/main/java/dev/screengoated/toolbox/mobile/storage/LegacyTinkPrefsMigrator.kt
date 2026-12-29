package dev.screengoated.toolbox.mobile.storage

import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.security.GeneralSecurityException
import java.security.MessageDigest
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Pure-JCA one-time migrator for legacy `androidx.security:security-crypto`
 * (Google Tink `AES256_SIV` keys + `AES256_GCM` values) preference files.
 *
 * Allows removing `androidx.security:security-crypto-ktx` (~245 KiB Tink DEX)
 * while seamlessly preserving every existing user's saved API keys and settings
 * under the same Android Keystore master key.
 */
internal object LegacyTinkPrefsMigrator {
    private const val TINK_KEY_KEYSET = "__androidx_security_crypto_encrypted_prefs_key_keyset__"
    private const val TINK_VALUE_KEYSET = "__androidx_security_crypto_encrypted_prefs_value_keyset__"
    private const val NULL_SENTINEL = "__NULL__"
    private const val TINK_PREFIX_BYTE: Byte = 0x01
    private const val GCM_IV_LEN = 12
    private const val GCM_TAG_BITS = 128

    internal data class TinkKey(
        val keyId: Int,
        val outputPrefixType: Int,
        val rawKey: ByteArray,
    )

    internal sealed class LegacyPrefValue {
        data class Str(val value: String?) : LegacyPrefValue()
        data class StrSet(val value: Set<String>?) : LegacyPrefValue()
        data class IntVal(val value: Int) : LegacyPrefValue()
        data class LongVal(val value: Long) : LegacyPrefValue()
        data class FloatVal(val value: Float) : LegacyPrefValue()
        data class BoolVal(val value: Boolean) : LegacyPrefValue()
    }

    fun isLegacyTinkStore(rawEntries: Map<String, *>): Boolean =
        rawEntries.containsKey(TINK_KEY_KEYSET) || rawEntries.containsKey(TINK_VALUE_KEYSET)

    fun decryptLegacyEntries(
        prefName: String,
        rawEntries: Map<String, *>,
        masterKey: SecretKey,
    ): Map<String, LegacyPrefValue> {
        val keyKeysetHex = rawEntries[TINK_KEY_KEYSET] as? String
            ?: throw GeneralSecurityException("Missing legacy Tink key keyset")
        val valueKeysetHex = rawEntries[TINK_VALUE_KEYSET] as? String
            ?: throw GeneralSecurityException("Missing legacy Tink value keyset")

        val sivKeys = unwrapTinkKeyset(decodeHex(keyKeysetHex), masterKey, expectedKeyBytes = 64)
        val gcmKeys = unwrapTinkKeyset(decodeHex(valueKeysetHex), masterKey, expectedKeyBytes = 32)
        val prefNameBytes = prefName.toByteArray(StandardCharsets.UTF_8)

        val migrated = LinkedHashMap<String, LegacyPrefValue>()
        for ((rawKey, rawVal) in rawEntries) {
            if (rawKey == TINK_KEY_KEYSET || rawKey == TINK_VALUE_KEYSET) continue
            val encValB64 = rawVal as? String
                ?: throw GeneralSecurityException("Unexpected non-string encrypted preference value")

            val encKeyBytes = decodeBase64(rawKey)
            val plainKeyBytes = decryptTinkSiv(sivKeys, encKeyBytes, prefNameBytes)
            val plainKey = String(plainKeyBytes, StandardCharsets.UTF_8)
            if (plainKey == NULL_SENTINEL) continue

            val encValBytes = decodeBase64(encValB64)
            val plainValBytes = decryptTinkGcm(gcmKeys, encValBytes, plainKey.toByteArray(StandardCharsets.UTF_8))
            migrated[plainKey] = decodeTypedPrefValue(plainValBytes)
        }
        return migrated
    }

    internal fun unwrapTinkKeyset(
        encryptedKeysetProto: ByteArray,
        masterKey: SecretKey,
        expectedKeyBytes: Int,
    ): List<TinkKey> {
        var encryptedKeyset: ByteArray? = null
        ProtoReader(encryptedKeysetProto).forEachField { fieldNumber, wireType, bytes, _ ->
            if (fieldNumber == 2 && wireType == 2) {
                encryptedKeyset = bytes
            }
        }
        val wrapped = encryptedKeyset
            ?: throw GeneralSecurityException("EncryptedKeyset missing ciphertext")
        if (wrapped.size < GCM_IV_LEN + 16) {
            throw GeneralSecurityException("EncryptedKeyset ciphertext truncated")
        }
        val iv = wrapped.copyOfRange(0, GCM_IV_LEN)
        val ct = wrapped.copyOfRange(GCM_IV_LEN, wrapped.size)
        val keysetProto = Cipher.getInstance("AES/GCM/NoPadding").run {
            init(Cipher.DECRYPT_MODE, masterKey, GCMParameterSpec(GCM_TAG_BITS, iv))
            doFinal(ct)
        }

        val keys = mutableListOf<TinkKey>()
        ProtoReader(keysetProto).forEachField { fieldNumber, wireType, bytes, _ ->
            if (fieldNumber == 2 && wireType == 2 && bytes != null) {
                parseKeysetEntry(bytes, expectedKeyBytes)?.let(keys::add)
            }
        }
        if (keys.isEmpty()) {
            throw GeneralSecurityException("Tink keyset contained no enabled keys")
        }
        return keys
    }

    private fun parseKeysetEntry(entryProto: ByteArray, expectedKeyBytes: Int): TinkKey? {
        var keyDataProto: ByteArray? = null
        var status = 0
        var keyId = 0
        var prefixType = 0
        ProtoReader(entryProto).forEachField { fieldNumber, wireType, bytes, varint ->
            when (fieldNumber) {
                1 -> if (wireType == 2) keyDataProto = bytes
                2 -> if (wireType == 0) status = varint.toInt()
                3 -> if (wireType == 0) keyId = varint.toInt()
                4 -> if (wireType == 0) prefixType = varint.toInt()
            }
        }
        if (status != 1 || keyDataProto == null) return null // 1 == ENABLED

        var keyValueProto: ByteArray? = null
        ProtoReader(keyDataProto!!).forEachField { fieldNumber, wireType, bytes, _ ->
            if (fieldNumber == 2 && wireType == 2) keyValueProto = bytes
        }
        val innerProto = keyValueProto ?: return null
        var rawKey: ByteArray? = null
        ProtoReader(innerProto).forEachField { fieldNumber, wireType, bytes, _ ->
            if (fieldNumber == 2 && wireType == 2) rawKey = bytes
        }
        val keyBytes = rawKey ?: return null
        if (keyBytes.size != expectedKeyBytes) {
            throw GeneralSecurityException("Unexpected Tink key length ${keyBytes.size}")
        }
        return TinkKey(keyId = keyId, outputPrefixType = prefixType, rawKey = keyBytes)
    }

    private fun decryptTinkSiv(
        keys: List<TinkKey>,
        ciphertext: ByteArray,
        aad: ByteArray,
    ): ByteArray {
        val (matchedKeys, payload) = matchTinkPrefix(keys, ciphertext)
        for (key in matchedKeys) {
            try {
                return AesSiv.decrypt(key.rawKey, payload, listOf(aad))
            } catch (_: GeneralSecurityException) {
                // Try next matching key in keyset.
            }
        }
        throw GeneralSecurityException("Failed to decrypt legacy Tink AES-SIV preference key")
    }

    private fun decryptTinkGcm(
        keys: List<TinkKey>,
        ciphertext: ByteArray,
        aad: ByteArray,
    ): ByteArray {
        val (matchedKeys, payload) = matchTinkPrefix(keys, ciphertext)
        if (payload.size < GCM_IV_LEN + 16) {
            throw GeneralSecurityException("Legacy Tink AES-GCM ciphertext truncated")
        }
        val iv = payload.copyOfRange(0, GCM_IV_LEN)
        val ct = payload.copyOfRange(GCM_IV_LEN, payload.size)
        for (key in matchedKeys) {
            try {
                val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                cipher.init(
                    Cipher.DECRYPT_MODE,
                    SecretKeySpec(key.rawKey, "AES"),
                    GCMParameterSpec(GCM_TAG_BITS, iv),
                )
                cipher.updateAAD(aad)
                return cipher.doFinal(ct)
            } catch (_: GeneralSecurityException) {
                // Try next matching key in keyset.
            }
        }
        throw GeneralSecurityException("Failed to decrypt legacy Tink AES-GCM preference value")
    }

    private fun matchTinkPrefix(
        keys: List<TinkKey>,
        ciphertext: ByteArray,
    ): Pair<List<TinkKey>, ByteArray> {
        if (ciphertext.size >= 5 && (ciphertext[0] == TINK_PREFIX_BYTE || ciphertext[0].toInt() == 0)) {
            val id = ((ciphertext[1].toInt() and 0xFF) shl 24) or
                ((ciphertext[2].toInt() and 0xFF) shl 16) or
                ((ciphertext[3].toInt() and 0xFF) shl 8) or
                (ciphertext[4].toInt() and 0xFF)
            val matching = keys.filter { it.keyId == id && it.outputPrefixType != 3 }
            if (matching.isNotEmpty()) {
                return matching to ciphertext.copyOfRange(5, ciphertext.size)
            }
        }
        val rawKeys = keys.filter { it.outputPrefixType == 3 }
        if (rawKeys.isNotEmpty()) return rawKeys to ciphertext
        throw GeneralSecurityException("No Tink key matches ciphertext prefix")
    }

    internal fun decodeTypedPrefValue(bytes: ByteArray): LegacyPrefValue {
        val buf = ByteBuffer.wrap(bytes)
        if (buf.remaining() < 4) throw GeneralSecurityException("Truncated legacy preference payload")
        return when (val typeId = buf.int) {
            0 -> { // STRING
                val len = buf.int
                if (len == -1) {
                    LegacyPrefValue.Str(null)
                } else {
                    val strBytes = ByteArray(len)
                    buf.get(strBytes)
                    LegacyPrefValue.Str(String(strBytes, StandardCharsets.UTF_8))
                }
            }
            1 -> { // STRING_SET
                val set = LinkedHashSet<String>()
                while (buf.hasRemaining()) {
                    val len = buf.int
                    val strBytes = ByteArray(len)
                    buf.get(strBytes)
                    set.add(String(strBytes, StandardCharsets.UTF_8))
                }
                if (set.size == 1 && set.contains(NULL_SENTINEL)) {
                    LegacyPrefValue.StrSet(null)
                } else {
                    LegacyPrefValue.StrSet(set)
                }
            }
            2 -> LegacyPrefValue.IntVal(buf.int)
            3 -> LegacyPrefValue.LongVal(buf.long)
            4 -> LegacyPrefValue.FloatVal(buf.float)
            5 -> LegacyPrefValue.BoolVal(buf.get().toInt() != 0)
            else -> throw GeneralSecurityException("Unknown legacy preference type $typeId")
        }
    }

    private fun decodeHex(hex: String): ByteArray {
        if (hex.length % 2 != 0) throw GeneralSecurityException("Invalid hex length")
        return ByteArray(hex.length / 2) { i ->
            val hi = Character.digit(hex[i * 2], 16)
            val lo = Character.digit(hex[i * 2 + 1], 16)
            if (hi < 0 || lo < 0) throw GeneralSecurityException("Invalid hex character")
            ((hi shl 4) or lo).toByte()
        }
    }

    private fun decodeBase64(encoded: String): ByteArray =
        Base64.getMimeDecoder().decode(encoded)

    /** RFC 5297 AES-SIV (supports 256-bit and 512-bit keys, i.e. AES-128-SIV and AES-256-SIV). */
    internal object AesSiv {
        private const val BLOCK_SIZE = 16

        fun encrypt(key: ByteArray, plaintext: ByteArray, associatedData: List<ByteArray>): ByteArray {
            require(key.size == 32 || key.size == 64) { "AES-SIV key must be 32 or 64 bytes" }
            val half = key.size / 2
            val k1 = key.copyOfRange(0, half)
            val k2 = key.copyOfRange(half, key.size)
            val v = s2v(k1, associatedData, plaintext)
            val ct = ctrCrypt(k2, v, plaintext)
            return v + ct
        }

        fun decrypt(key: ByteArray, ciphertext: ByteArray, associatedData: List<ByteArray>): ByteArray {
            require(key.size == 32 || key.size == 64) { "AES-SIV key must be 32 or 64 bytes" }
            if (ciphertext.size < BLOCK_SIZE) {
                throw GeneralSecurityException("AES-SIV ciphertext shorter than tag")
            }
            val half = key.size / 2
            val k1 = key.copyOfRange(0, half)
            val k2 = key.copyOfRange(half, key.size)
            val v = ciphertext.copyOfRange(0, BLOCK_SIZE)
            val ct = ciphertext.copyOfRange(BLOCK_SIZE, ciphertext.size)
            val plaintext = ctrCrypt(k2, v, ct)
            val expectedV = s2v(k1, associatedData, plaintext)
            if (!MessageDigest.isEqual(v, expectedV)) {
                throw GeneralSecurityException("AES-SIV authentication tag mismatch")
            }
            return plaintext
        }

        private fun ctrCrypt(k2: ByteArray, v: ByteArray, input: ByteArray): ByteArray {
            if (input.isEmpty()) return ByteArray(0)
            val q = v.copyOf()
            q[8] = (q[8].toInt() and 0x7F).toByte()
            q[12] = (q[12].toInt() and 0x7F).toByte()
            val cipher = Cipher.getInstance("AES/CTR/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, SecretKeySpec(k2, "AES"), IvParameterSpec(q))
            return cipher.doFinal(input)
        }

        private fun s2v(k1: ByteArray, associatedData: List<ByteArray>, plaintext: ByteArray): ByteArray {
            if (associatedData.isEmpty() && plaintext.isEmpty()) {
                val one = ByteArray(BLOCK_SIZE)
                one[BLOCK_SIZE - 1] = 1
                return aesCmac(k1, one)
            }
            var d = aesCmac(k1, ByteArray(BLOCK_SIZE))
            for (ad in associatedData) {
                d = xor(dbl(d), aesCmac(k1, ad))
            }
            val t = if (plaintext.size >= BLOCK_SIZE) {
                val out = plaintext.copyOf()
                val start = out.size - BLOCK_SIZE
                for (i in 0 until BLOCK_SIZE) {
                    out[start + i] = (out[start + i].toInt() xor d[i].toInt()).toByte()
                }
                out
            } else {
                val padded = ByteArray(BLOCK_SIZE)
                System.arraycopy(plaintext, 0, padded, 0, plaintext.size)
                padded[plaintext.size] = 0x80.toByte()
                xor(dbl(d), padded)
            }
            return aesCmac(k1, t)
        }

        private fun aesCmac(key: ByteArray, input: ByteArray): ByteArray {
            val ecb = Cipher.getInstance("AES/ECB/NoPadding")
            ecb.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "AES"))
            val l = ecb.doFinal(ByteArray(BLOCK_SIZE))
            val kSub1 = dbl(l)
            val kSub2 = dbl(kSub1)

            val blockCount = maxOf(1, (input.size + BLOCK_SIZE - 1) / BLOCK_SIZE)
            val completeLast = input.isNotEmpty() && input.size % BLOCK_SIZE == 0
            val lastBlock = ByteArray(BLOCK_SIZE)
            val lastOffset = (blockCount - 1) * BLOCK_SIZE
            if (completeLast) {
                for (i in 0 until BLOCK_SIZE) {
                    lastBlock[i] = (input[lastOffset + i].toInt() xor kSub1[i].toInt()).toByte()
                }
            } else {
                val rem = input.size - lastOffset
                System.arraycopy(input, lastOffset, lastBlock, 0, rem)
                lastBlock[rem] = 0x80.toByte()
                for (i in 0 until BLOCK_SIZE) {
                    lastBlock[i] = (lastBlock[i].toInt() xor kSub2[i].toInt()).toByte()
                }
            }

            var x = ByteArray(BLOCK_SIZE)
            for (b in 0 until blockCount - 1) {
                val off = b * BLOCK_SIZE
                for (i in 0 until BLOCK_SIZE) {
                    x[i] = (x[i].toInt() xor input[off + i].toInt()).toByte()
                }
                x = ecb.doFinal(x)
            }
            for (i in 0 until BLOCK_SIZE) {
                x[i] = (x[i].toInt() xor lastBlock[i].toInt()).toByte()
            }
            return ecb.doFinal(x)
        }

        private fun dbl(block: ByteArray): ByteArray {
            val out = ByteArray(BLOCK_SIZE)
            var carry = 0
            for (i in BLOCK_SIZE - 1 downTo 0) {
                val v = block[i].toInt() and 0xFF
                out[i] = (((v shl 1) or carry) and 0xFF).toByte()
                carry = (v ushr 7) and 1
            }
            if (carry != 0) {
                out[BLOCK_SIZE - 1] = (out[BLOCK_SIZE - 1].toInt() xor 0x87).toByte()
            }
            return out
        }

        private fun xor(a: ByteArray, b: ByteArray): ByteArray =
            ByteArray(BLOCK_SIZE) { i -> (a[i].toInt() xor b[i].toInt()).toByte() }
    }

    private class ProtoReader(private val data: ByteArray) {
        fun forEachField(visitor: (fieldNumber: Int, wireType: Int, bytes: ByteArray?, varint: Long) -> Unit) {
            var pos = 0
            while (pos < data.size) {
                val tag = readVarint(pos)
                pos = tag.second
                val fieldNumber = (tag.first ushr 3).toInt()
                val wireType = (tag.first and 0x7L).toInt()
                when (wireType) {
                    0 -> {
                        val v = readVarint(pos)
                        pos = v.second
                        visitor(fieldNumber, wireType, null, v.first)
                    }
                    1 -> {
                        if (pos + 8 > data.size) throw GeneralSecurityException("Truncated protobuf fixed64")
                        pos += 8
                    }
                    2 -> {
                        val len = readVarint(pos)
                        pos = len.second
                        val size = len.first.toInt()
                        if (size < 0 || pos + size > data.size) {
                            throw GeneralSecurityException("Invalid protobuf length-delimited field")
                        }
                        visitor(fieldNumber, wireType, data.copyOfRange(pos, pos + size), 0L)
                        pos += size
                    }
                    5 -> {
                        if (pos + 4 > data.size) throw GeneralSecurityException("Truncated protobuf fixed32")
                        pos += 4
                    }
                    else -> throw GeneralSecurityException("Unsupported protobuf wire type $wireType")
                }
            }
        }

        private fun readVarint(start: Int): Pair<Long, Int> {
            var pos = start
            var result = 0L
            var shift = 0
            while (pos < data.size && shift < 64) {
                val b = data[pos++].toInt() and 0xFF
                result = result or ((b and 0x7F).toLong() shl shift)
                if ((b and 0x80) == 0) return result to pos
                shift += 7
            }
            throw GeneralSecurityException("Malformed protobuf varint")
        }
    }
}
