package brisa.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties.BLOCK_MODE_GCM
import android.security.keystore.KeyProperties.ENCRYPTION_PADDING_NONE
import android.security.keystore.KeyProperties.KEY_ALGORITHM_AES
import android.security.keystore.KeyProperties.PURPOSE_DECRYPT
import android.security.keystore.KeyProperties.PURPOSE_ENCRYPT
import android.util.AtomicFile
import android.util.Log
import brisa.core.KeyVault
import brisa.core.VaultException
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val STORE = "AndroidKeyStore"
private const val ALIAS = "brisa-ai-keys"
private const val CIPHER = "AES/GCM/NoPadding"
private const val TAG_BITS = 128

/**
 * The AI keys: encrypted files that no backup takes, with a key that never
 * leaves Android's key store. Neither a key nor its length is ever logged.
 */
class Keys(context: Context) : KeyVault {
    private val dir = File(context.noBackupFilesDir, "keys")

    private fun file(name: String) = AtomicFile(File(dir, name))

    override fun load(name: String): String? = guarded {
        val file = file(name)
        // `AtomicFile` may have only its half-done predecessor.
        if (!file.baseFile.exists()) return@guarded null
        val bytes = file.readFully()
        val iv = bytes.copyOfRange(1, 1 + bytes[0])
        val cipher = Cipher.getInstance(CIPHER)
        // The key is gone (a restored phone): as if none was saved.
        val secret = secret() ?: return@guarded null
        cipher.init(Cipher.DECRYPT_MODE, secret, GCMParameterSpec(TAG_BITS, iv))
        // One name's file is of no use under another.
        cipher.updateAAD(name.toByteArray())
        String(cipher.doFinal(bytes, 1 + iv.size, bytes.size - 1 - iv.size), Charsets.UTF_8)
    }

    override fun save(name: String, key: String) = guarded {
        dir.mkdirs()
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.ENCRYPT_MODE, secret() ?: newSecret())
        cipher.updateAAD(name.toByteArray())
        val locked = cipher.doFinal(key.toByteArray())
        val file = file(name)
        val out = file.startWrite()
        try {
            out.write(byteArrayOf(cipher.iv.size.toByte()) + cipher.iv + locked)
            file.finishWrite(out)
        } catch (e: Exception) {
            file.failWrite(out)
            throw e
        }
    }

    override fun remove(name: String) = guarded { file(name).delete() }

    private fun secret(): SecretKey? =
        KeyStore.getInstance(STORE).apply { load(null) }.getKey(ALIAS, null) as SecretKey?

    private fun newSecret(): SecretKey = KeyGenerator.getInstance(KEY_ALGORITHM_AES, STORE).run {
        init(
            KeyGenParameterSpec.Builder(ALIAS, PURPOSE_ENCRYPT or PURPOSE_DECRYPT)
                .setBlockModes(BLOCK_MODE_GCM)
                .setEncryptionPaddings(ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        generateKey()
    }

    @Synchronized
    private fun <T> guarded(block: () -> T): T = try {
        block()
    } catch (e: Exception) {
        // Only the kind of error.
        Log.w("Brisa", "keys: ${e.javaClass.simpleName}")
        throw VaultException.Failed()
    }
}
