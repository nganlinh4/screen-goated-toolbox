package dev.screengoated.toolbox.mobile.downloader

import java.math.BigInteger
import java.security.KeyFactory
import java.security.MessageDigest
import java.security.PublicKey
import java.security.Signature
import java.security.interfaces.RSAPublicKey
import java.security.spec.RSAPublicKeySpec
import java.util.Base64

/**
 * Minimal, dependency-free RFC 4880 OpenPGP v4 detached RSA signature verifier
 * backed by standard Android JCA (`KeyFactory("RSA")` + `Signature`).
 *
 * Replaces `org.bouncycastle:bcpg-jdk15to18` (~404 KiB DEX) for verifying
 * upstream yt-dlp `SHA2-256SUMS.sig` proofs against the pinned release key.
 */
internal object OpenPgpVerifier {
    private const val TAG_SIGNATURE = 2
    private const val TAG_PUBLIC_KEY = 6
    private const val TAG_PUBLIC_SUBKEY = 14

    private const val SIG_TYPE_BINARY = 0x00
    private const val PK_ALG_RSA_ENC_SIGN = 1
    private const val PK_ALG_RSA_SIGN_ONLY = 3

    private const val SUBPACKET_ISSUER_KEY_ID = 16
    private const val SUBPACKET_ISSUER_FINGERPRINT = 33

    private const val CRC24_INIT = 0xB704CE
    private const val CRC24_POLY = 0x1864CFB

    private data class Packet(val tag: Int, val body: ByteArray)

    fun verifyDetachedSignature(
        keyBytes: ByteArray,
        message: ByteArray,
        signatureBytes: ByteArray,
    ): Boolean {
        val publicKeys = parsePublicKeys(decodeOpenPgpInput(keyBytes))
        require(publicKeys.isNotEmpty()) { "No supported OpenPGP public keys found" }

        val sigPackets = parsePackets(decodeOpenPgpInput(signatureBytes))
        require(sigPackets.size == 1 && sigPackets[0].tag == TAG_SIGNATURE) {
            "The yt-dlp release must contain one detached checksum signature"
        }

        val sig = parseV4Signature(sigPackets[0].body)
        val signerKey = requireNotNull(publicKeys[sig.issuerKeyId]) {
            "Unknown yt-dlp release signing key"
        }

        val jcaHash = when (sig.hashAlg) {
            8 -> "SHA-256" to "SHA256withRSA"
            9 -> "SHA-384" to "SHA384withRSA"
            10 -> "SHA-512" to "SHA512withRSA"
            else -> throw IllegalArgumentException("Unsupported OpenPGP hash algorithm: ${sig.hashAlg}")
        }

        val hashedHeader = sig.rawBody.copyOfRange(0, sig.hashedRegionEnd)
        val trailer = byteArrayOf(
            0x04,
            0xFF.toByte(),
            ((hashedHeader.size ushr 24) and 0xFF).toByte(),
            ((hashedHeader.size ushr 16) and 0xFF).toByte(),
            ((hashedHeader.size ushr 8) and 0xFF).toByte(),
            (hashedHeader.size and 0xFF).toByte(),
        )

        val digest = MessageDigest.getInstance(jcaHash.first).apply {
            update(message)
            update(hashedHeader)
            update(trailer)
        }.digest()
        if (digest[0] != sig.left16[0] || digest[1] != sig.left16[1]) {
            return false
        }

        val modulusLen = (signerKey.modulus.bitLength() + 7) / 8
        val sigPadded = toFixedLengthUnsigned(sig.rsaSignature, modulusLen) ?: return false

        val verifier = Signature.getInstance(jcaHash.second)
        verifier.initVerify(signerKey)
        verifier.update(message)
        verifier.update(hashedHeader)
        verifier.update(trailer)
        return verifier.verify(sigPadded)
    }

    internal fun decodeOpenPgpInput(raw: ByteArray): ByteArray {
        val trimmed = trimLeadingAsciiWhitespace(raw)
        if (trimmed.isNotEmpty() && (trimmed[0].toInt() and 0x80) != 0) {
            return trimmed
        }
        return unarmor(raw.decodeToString())
    }

    private fun trimLeadingAsciiWhitespace(bytes: ByteArray): ByteArray {
        var i = 0
        while (i < bytes.size && bytes[i].toInt() in intArrayOf(' '.code, '\t'.code, '\r'.code, '\n'.code)) {
            i++
        }
        return if (i == 0) bytes else bytes.copyOfRange(i, bytes.size)
    }

    private fun unarmor(text: String): ByteArray {
        val lines = text.replace("\r\n", "\n").replace('\r', '\n').split('\n')
        var inBlock = false
        var seenBlank = false
        val body = StringBuilder()
        var crcBase64: String? = null
        var sawEnd = false

        for (rawLine in lines) {
            val line = rawLine.trimEnd()
            if (!inBlock) {
                if (line.startsWith("-----BEGIN PGP ") && line.endsWith("-----")) {
                    inBlock = true
                }
                continue
            }
            if (line.startsWith("-----END PGP ") && line.endsWith("-----")) {
                sawEnd = true
                break
            }
            if (!seenBlank) {
                if (line.isEmpty()) seenBlank = true
                continue
            }
            if (line.startsWith("=")) {
                crcBase64 = line.substring(1).trim()
                continue
            }
            if (line.isNotEmpty()) {
                body.append(line.trim())
            }
        }
        require(inBlock && seenBlank && sawEnd && body.isNotEmpty()) {
            "Malformed ASCII-armored OpenPGP block"
        }
        val decoded = Base64.getDecoder().decode(body.toString())
        if (crcBase64 != null) {
            val crcBytes = Base64.getDecoder().decode(crcBase64)
            require(crcBytes.size == 3) { "Malformed OpenPGP armor CRC-24" }
            val expectedCrc = ((crcBytes[0].toInt() and 0xFF) shl 16) or
                ((crcBytes[1].toInt() and 0xFF) shl 8) or
                (crcBytes[2].toInt() and 0xFF)
            require(crc24(decoded) == expectedCrc) { "OpenPGP armor CRC-24 mismatch" }
        }
        return decoded
    }

    private fun crc24(data: ByteArray): Int {
        var crc = CRC24_INIT
        for (b in data) {
            crc = crc xor ((b.toInt() and 0xFF) shl 16)
            repeat(8) {
                crc = crc shl 1
                if ((crc and 0x1000000) != 0) {
                    crc = crc xor CRC24_POLY
                }
            }
        }
        return crc and 0xFFFFFF
    }

    private fun parsePackets(data: ByteArray): List<Packet> {
        val packets = mutableListOf<Packet>()
        var offset = 0
        while (offset < data.size) {
            val header = data[offset++].toInt() and 0xFF
            require((header and 0x80) != 0) { "Invalid OpenPGP packet header" }
            val tag: Int
            val length: Int
            if ((header and 0x40) != 0) {
                tag = header and 0x3F
                require(offset < data.size) { "Truncated OpenPGP packet length" }
                val b0 = data[offset++].toInt() and 0xFF
                length = when {
                    b0 < 192 -> b0
                    b0 < 224 -> {
                        require(offset < data.size) { "Truncated OpenPGP 2-byte length" }
                        ((b0 - 192) shl 8) + (data[offset++].toInt() and 0xFF) + 192
                    }
                    b0 == 255 -> {
                        require(offset + 4 <= data.size) { "Truncated OpenPGP 5-byte length" }
                        val len = readU32(data, offset)
                        offset += 4
                        len
                    }
                    else -> throw IllegalArgumentException("Unsupported partial OpenPGP packet length")
                }
            } else {
                tag = (header ushr 2) and 0x0F
                length = when (header and 0x03) {
                    0 -> {
                        require(offset < data.size) { "Truncated OpenPGP old 1-byte length" }
                        data[offset++].toInt() and 0xFF
                    }
                    1 -> {
                        require(offset + 2 <= data.size) { "Truncated OpenPGP old 2-byte length" }
                        val len = readU16(data, offset)
                        offset += 2
                        len
                    }
                    2 -> {
                        require(offset + 4 <= data.size) { "Truncated OpenPGP old 4-byte length" }
                        val len = readU32(data, offset)
                        offset += 4
                        len
                    }
                    else -> data.size - offset
                }
            }
            require(length >= 0 && offset + length <= data.size) { "OpenPGP packet exceeds input" }
            packets += Packet(tag, data.copyOfRange(offset, offset + length))
            offset += length
        }
        return packets
    }

    private fun parsePublicKeys(data: ByteArray): Map<Long, RSAPublicKey> {
        val keys = LinkedHashMap<Long, RSAPublicKey>()
        val factory = KeyFactory.getInstance("RSA")
        for (packet in parsePackets(data)) {
            if (packet.tag != TAG_PUBLIC_KEY && packet.tag != TAG_PUBLIC_SUBKEY) continue
            val body = packet.body
            if (body.size < 6 || (body[0].toInt() and 0xFF) != 4) continue
            val pkAlg = body[5].toInt() and 0xFF
            if (pkAlg != PK_ALG_RSA_ENC_SIGN && pkAlg != PK_ALG_RSA_SIGN_ONLY) continue

            val cursor = Cursor(body, 6)
            val modulus = cursor.readMpi()
            val exponent = cursor.readMpi()
            require(cursor.pos == body.size) { "Trailing bytes in OpenPGP RSA public key" }

            val keyId = computeV4KeyId(body)
            val key: PublicKey = factory.generatePublic(RSAPublicKeySpec(modulus, exponent))
            keys[keyId] = key as RSAPublicKey
        }
        return keys
    }

    private fun computeV4KeyId(publicKeyBody: ByteArray): Long {
        val len = publicKeyBody.size
        val fp = MessageDigest.getInstance("SHA-1").apply {
            update(0x99.toByte())
            update(((len ushr 8) and 0xFF).toByte())
            update((len and 0xFF).toByte())
            update(publicKeyBody)
        }.digest()
        return readS64(fp, 12)
    }

    private data class ParsedV4Signature(
        val rawBody: ByteArray,
        val hashAlg: Int,
        val hashedRegionEnd: Int,
        val issuerKeyId: Long,
        val left16: ByteArray,
        val rsaSignature: BigInteger,
    )

    private fun parseV4Signature(body: ByteArray): ParsedV4Signature {
        require(body.size >= 10) { "Truncated OpenPGP signature packet" }
        val version = body[0].toInt() and 0xFF
        val sigType = body[1].toInt() and 0xFF
        val pkAlg = body[2].toInt() and 0xFF
        val hashAlg = body[3].toInt() and 0xFF
        require(version == 4) { "Unsupported OpenPGP signature version: $version" }
        require(sigType == SIG_TYPE_BINARY) { "Unsupported OpenPGP signature type: $sigType" }
        require(pkAlg == PK_ALG_RSA_ENC_SIGN || pkAlg == PK_ALG_RSA_SIGN_ONLY) {
            "Unsupported OpenPGP signature algorithm: $pkAlg"
        }

        val hashedLen = readU16(body, 4)
        val hashedStart = 6
        val hashedEnd = hashedStart + hashedLen
        require(hashedEnd + 2 <= body.size) { "Truncated OpenPGP hashed subpackets" }
        val hashedIssuer = extractIssuerKeyId(body, hashedStart, hashedEnd)

        val unhashedLen = readU16(body, hashedEnd)
        val unhashedStart = hashedEnd + 2
        val unhashedEnd = unhashedStart + unhashedLen
        require(unhashedEnd + 2 <= body.size) { "Truncated OpenPGP unhashed subpackets" }
        val unhashedIssuer = extractIssuerKeyId(body, unhashedStart, unhashedEnd)
        val issuerKeyId = hashedIssuer ?: unhashedIssuer
            ?: throw IllegalArgumentException("OpenPGP signature is missing issuer key ID")

        val left16 = byteArrayOf(body[unhashedEnd], body[unhashedEnd + 1])
        val cursor = Cursor(body, unhashedEnd + 2)
        val rsaSignature = cursor.readMpi()
        require(cursor.pos == body.size) { "Trailing bytes in OpenPGP signature packet" }

        return ParsedV4Signature(
            rawBody = body,
            hashAlg = hashAlg,
            hashedRegionEnd = hashedEnd,
            issuerKeyId = issuerKeyId,
            left16 = left16,
            rsaSignature = rsaSignature,
        )
    }

    private fun extractIssuerKeyId(data: ByteArray, start: Int, end: Int): Long? {
        var pos = start
        var keyId: Long? = null
        while (pos < end) {
            val b0 = data[pos++].toInt() and 0xFF
            val subLen = when {
                b0 < 192 -> b0
                b0 < 255 -> {
                    require(pos < end) { "Truncated OpenPGP subpacket length" }
                    ((b0 - 192) shl 8) + (data[pos++].toInt() and 0xFF) + 192
                }
                else -> {
                    require(pos + 4 <= end) { "Truncated OpenPGP 5-byte subpacket length" }
                    val len = readU32(data, pos)
                    pos += 4
                    len
                }
            }
            require(subLen >= 1 && pos + subLen <= end) { "Invalid OpenPGP subpacket bounds" }
            val subType = data[pos].toInt() and 0x7F
            val payloadStart = pos + 1
            val payloadLen = subLen - 1
            when (subType) {
                SUBPACKET_ISSUER_FINGERPRINT -> {
                    if (payloadLen == 21 && (data[payloadStart].toInt() and 0xFF) == 4) {
                        keyId = readS64(data, payloadStart + 13)
                    }
                }
                SUBPACKET_ISSUER_KEY_ID -> {
                    if (payloadLen == 8 && keyId == null) {
                        keyId = readS64(data, payloadStart)
                    }
                }
            }
            pos += subLen
        }
        return keyId
    }

    private class Cursor(private val data: ByteArray, var pos: Int) {
        fun readMpi(): BigInteger {
            require(pos + 2 <= data.size) { "Truncated OpenPGP MPI header" }
            val bits = readU16(data, pos)
            pos += 2
            val byteLen = (bits + 7) / 8
            require(byteLen > 0 && pos + byteLen <= data.size) { "Truncated OpenPGP MPI payload" }
            val value = BigInteger(1, data.copyOfRange(pos, pos + byteLen))
            require(value.bitLength() == bits) { "Non-canonical OpenPGP MPI bit length" }
            pos += byteLen
            return value
        }
    }

    private fun toFixedLengthUnsigned(value: BigInteger, size: Int): ByteArray? {
        val raw = value.toByteArray()
        val srcOffset = if (raw.size > 1 && raw[0].toInt() == 0) 1 else 0
        val len = raw.size - srcOffset
        if (len > size) return null
        val out = ByteArray(size)
        System.arraycopy(raw, srcOffset, out, size - len, len)
        return out
    }

    private fun readU16(data: ByteArray, offset: Int): Int =
        ((data[offset].toInt() and 0xFF) shl 8) or (data[offset + 1].toInt() and 0xFF)

    private fun readU32(data: ByteArray, offset: Int): Int {
        val v = ((data[offset].toLong() and 0xFF) shl 24) or
            ((data[offset + 1].toLong() and 0xFF) shl 16) or
            ((data[offset + 2].toLong() and 0xFF) shl 8) or
            (data[offset + 3].toLong() and 0xFF)
        require(v in 0L..Int.MAX_VALUE.toLong()) { "OpenPGP length exceeds supported range" }
        return v.toInt()
    }

    private fun readS64(data: ByteArray, offset: Int): Long {
        var result = 0L
        for (i in 0 until 8) {
            result = (result shl 8) or (data[offset + i].toLong() and 0xFF)
        }
        return result
    }
}
