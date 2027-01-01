package dev.screengoated.toolbox.mobile.uiassets

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import dev.screengoated.toolbox.mobile.shared.io.cacheFileIdentity
import dev.screengoated.toolbox.mobile.shared.io.matchesCacheFile
import dev.screengoated.toolbox.mobile.shared.io.readCacheFile
import dev.screengoated.toolbox.mobile.shared.io.readExactBytes
import dev.screengoated.toolbox.mobile.shared.io.regularCachePath
import dev.screengoated.toolbox.mobile.shared.io.writeCacheFile
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.nio.channels.FileChannel
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.StandardOpenOption.CREATE
import java.nio.file.StandardOpenOption.WRITE
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.KeyGenerator
import javax.crypto.Mac
import javax.crypto.SecretKey

/** A bounded, authenticated installer inventory kept outside the downloaded
 * content. Losing either the key or the inventory never authorizes a delete.
 */
internal class UiAssetRetention(
    private val records: File,
    private val secret: () -> SecretKey = { deviceKey },
    private val identity: (Path) -> String? = ::cacheFileIdentity,
) {
    private data class Pack(val hash: String, val files: List<UiAssetFileSpec>) {
        val folder get() = hash.take(16)
    }

    // Never wait for another process or make a verified pack unavailable if
    // storage, file identity or the device keystore is temporarily unavailable.
    fun recordVerified(dir: File, contract: UiAssetPackContract) {
        try {
            val parent = requireNotNull(dir.parentFile)
            require(dir.name == contract.sha256.take(16) && parent.name == contract.id)
            require(regularCachePath(records) && regularCachePath(dir))
            Files.createDirectories(records.toPath())
            withLease(contract.id) {
                val record = File(records, "${contract.id}.bin")
                val previous = if (Files.notExists(record.toPath(), NOFOLLOW_LINKS)) {
                    emptyList()
                } else {
                    read(record, contract.id)
                }
                val active = Pack(contract.sha256, contract.files)
                if (previous.firstOrNull() == active) return
                val prior = previous.filterNot { it.folder == active.folder }
                if (prior.size > 1 && !VerifiedAssetPackStore.verifyDirectory(dir, contract)) return
                val fallback = prior.firstOrNull { intact(parent, it) }
                // Keep a healthy rollback before trying to retire anything.
                if (fallback != null) {
                    for (pack in prior) {
                        if (pack != fallback && intact(parent, pack)) deleteOwned(parent, pack)
                    }
                }
                write(record, contract.id, listOfNotNull(active, fallback))
            }
        } catch (_: Exception) {
            // Try again on the next cold verification.
        }
    }

    /** Removes every recorded version of a pack the app no longer uses. The
     * record goes last, so a refused or interrupted removal is tried again.
     */
    fun removePack(parent: File) {
        val record = File(records, "${parent.name}.bin")
        try {
            if (Files.notExists(record.toPath(), NOFOLLOW_LINKS)) return
            require(regularCachePath(records) && regularCachePath(parent))
            withLease(parent.name) {
                for (pack in read(record, parent.name)) {
                    if (intact(parent, pack)) deleteOwned(parent, pack)
                }
                Files.deleteIfExists(parent.toPath()) // Only an empty directory.
                Files.delete(record.toPath())
            }
            Files.deleteIfExists(File(records, "${parent.name}.lock").toPath())
        } catch (_: Exception) {
            // Try again at the next app start.
        }
    }

    private inline fun withLease(id: String, action: () -> Unit) {
        val lock = File(records, "$id.lock").toPath()
        FileChannel.open(lock, CREATE, WRITE, NOFOLLOW_LINKS).use { channel ->
            val lease = channel.tryLock() ?: return
            lease.use { action() }
        }
    }

    private fun intact(parent: File, pack: Pack): Boolean {
        val dir = File(parent, pack.folder)
        if (!regularCachePath(dir) || !dir.isDirectory) return false
        val expected = mutableSetOf<File>()
        for (spec in pack.files) {
            val file = VerifiedAssetPackStore.resolveSafeFile(dir, spec.path) ?: return false
            if (!matchesCacheFile(file, spec.sizeBytes, spec.sha256)) return false
            var node = file
            while (node != dir) {
                expected.add(node)
                node = node.parentFile ?: return false
            }
        }
        // Check only known directories. Never descend into an unknown entry.
        for (folder in expected.filter(File::isDirectory) + dir) {
            if (!regularCachePath(folder)) return false
            val contents = folder.listFiles() ?: return false
            if (contents.any { it !in expected }) return false
        }
        return true
    }

    private fun deleteOwned(parent: File, pack: Pack) {
        val dir = File(parent, pack.folder)
        val folders = mutableSetOf<File>()
        for (spec in pack.files) {
            val file = requireNotNull(VerifiedAssetPackStore.resolveSafeFile(dir, spec.path))
            check(matchesCacheFile(file, spec.sizeBytes, spec.sha256, identity))
            var node = requireNotNull(file.parentFile)
            while (node != dir) {
                folders.add(node)
                node = requireNotNull(node.parentFile)
            }
        }
        for (folder in folders.sortedByDescending { it.path.length } + dir) {
            check(regularCachePath(folder) && folder.isDirectory)
            Files.delete(folder.toPath()) // Only empty directories.
        }
    }

    private fun tag(data: ByteArray): ByteArray = Mac.getInstance("HmacSHA256").run {
        init(secret())
        doFinal(data)
    }

    private fun write(record: File, id: String, packs: List<Pack>) {
        val bytes = ByteArrayOutputStream()
        DataOutputStream(bytes).use { output ->
            output.writeUTF("ui-asset-inventory-v1")
            output.writeUTF(id)
            output.writeInt(packs.size)
            for (pack in packs) {
                output.writeUTF(pack.hash)
                output.writeInt(pack.files.size)
                for (item in pack.files) {
                    output.writeUTF(item.path)
                    output.writeLong(item.sizeBytes)
                    output.writeUTF(item.sha256)
                }
            }
        }
        val body = bytes.toByteArray()
        require(body.size <= MAX_BODY)
        val mac = tag(body)
        writeCacheFile(record) { out ->
            out.write(mac)
            out.write(body)
        }
    }

    private fun read(record: File, id: String): List<Pack> = readCacheFile(record) { input, size ->
        require(size in 33L..(MAX_BODY + 32L))
        val signature = ByteArray(32)
        input.readFully(signature)
        val body = input.readExactBytes(size.toInt() - 32)
        require(MessageDigest.isEqual(tag(body), signature))
        DataInputStream(body.inputStream()).use { data ->
            require(data.readUTF() == "ui-asset-inventory-v1" && data.readUTF() == id)
            val count = data.readInt()
            require(count in 1..2)
            val packs = List(count) {
                val hash = data.readUTF()
                val files = data.readInt()
                require(hash.matches(Regex("[0-9a-f]{64}")) && files in 1..64)
                Pack(hash, List(files) { UiAssetFileSpec(data.readUTF(), data.readLong(), data.readUTF()) })
            }
            require(data.read() == -1)
            packs
        }
    }

    private companion object {
        const val MAX_BODY = 256 * 1024
        const val ALIAS = "sgt-ui-asset-inventory-v1"
        val deviceKey: SecretKey by lazy {
            val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            store.getKey(ALIAS, null) as? SecretKey ?: KeyGenerator
                .getInstance(KeyProperties.KEY_ALGORITHM_HMAC_SHA256, "AndroidKeyStore")
                .apply {
                    init(
                        KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
                            .setDigests(KeyProperties.DIGEST_SHA256)
                            .build(),
                    )
                }.generateKey()
        }
    }
}
