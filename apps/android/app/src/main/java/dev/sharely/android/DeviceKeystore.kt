package dev.sharely.android

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import uniffi.sharely_ffi.KeyStore
import uniffi.sharely_ffi.SharelyException
import java.security.KeyStore as JavaKeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Seals the device's key seed with an AES-256-GCM key that lives in Android
 * Keystore (in StrongBox where the phone has one) and never leaves it (ADR 0003).
 * The key is tied to this install: it is not backed up, and uninstalling the app
 * deletes it, so a copied database cannot be opened elsewhere.
 *
 * Sealed form: a version byte, the 12-byte GCM nonce, then ciphertext and tag.
 */
class DeviceKeystore : KeyStore {
    override fun seal(plaintext: ByteArray): ByteArray = guarded("seal the device key") {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val nonce = cipher.iv
        check(nonce.size == NONCE_BYTES) { "unexpected nonce size" }
        byteArrayOf(VERSION) + nonce + cipher.doFinal(plaintext)
    }

    override fun unseal(sealed: ByteArray): ByteArray = guarded("unseal the device key") {
        require(sealed.size > 1 + NONCE_BYTES && sealed[0] == VERSION) { "unknown sealed format" }
        val key = existingKey()
            ?: throw IllegalStateException("its keystore key is gone; this device's keys cannot be recovered")
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, sealed, 1, NONCE_BYTES))
        cipher.doFinal(sealed, 1 + NONCE_BYTES, sealed.size - 1 - NONCE_BYTES)
    }

    private fun existingKey(): SecretKey? {
        val store = JavaKeyStore.getInstance(PROVIDER).apply { load(null) }
        return (store.getEntry(ALIAS, null) as? JavaKeyStore.SecretKeyEntry)?.secretKey
    }

    @Synchronized
    private fun key(): SecretKey = existingKey() ?: create(strongBox = Build.VERSION.SDK_INT >= 28)

    private fun create(strongBox: Boolean): SecretKey {
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            // A fresh random nonce from the keystore for every seal.
            .setRandomizedEncryptionRequired(true)
            .apply { if (strongBox && Build.VERSION.SDK_INT >= 28) setIsStrongBoxBacked(true) }
            .build()
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER)
        return try {
            generator.init(spec)
            generator.generateKey()
        } catch (error: Exception) {
            // Phones without StrongBox fall back to the TEE-backed keystore.
            if (strongBox && Build.VERSION.SDK_INT >= 28 && error is StrongBoxUnavailableException) {
                create(strongBox = false)
            } else {
                throw error
            }
        }
    }

    /** The core only understands its own error type from a callback. */
    private inline fun guarded(what: String, block: () -> ByteArray): ByteArray =
        try {
            block()
        } catch (error: SharelyException) {
            throw error
        } catch (error: Exception) {
            throw SharelyException.Operation("Could not $what: ${error.message ?: error.javaClass.simpleName}")
        }

    companion object {
        /** Delete the keystore key, after the data it sealed was erased. */
        fun forget() {
            JavaKeyStore.getInstance(PROVIDER).apply { load(null) }.deleteEntry(ALIAS)
        }

        private const val PROVIDER = "AndroidKeyStore"
        private const val ALIAS = "sharely-device-seed"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val VERSION: Byte = 1
        private const val NONCE_BYTES = 12
        private const val TAG_BITS = 128
    }
}
