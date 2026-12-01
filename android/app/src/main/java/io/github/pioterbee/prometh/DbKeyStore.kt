package io.github.pioterbee.prometh

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Klucz bazy SQLCipher (32 losowe bajty), przechowywany na dysku w postaci
 * zaszyfrowanej kluczem AES-256 z Android Keystore. Klucz Keystore nigdy nie
 * opuszcza sprzętowego magazynu kluczy (US-1.1, US-6.1).
 */
object DbKeyStore {
    private const val KEYSTORE = "AndroidKeyStore"
    private const val WRAP_ALIAS = "prometh_db_key_wrap"
    private const val FILE_NAME = "db_key.bin"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"
    private const val IV_LEN = 12

    fun getOrCreate(context: Context): ByteArray {
        val file = File(context.noBackupFilesDir, FILE_NAME)
        val wrapKey = loadOrCreateWrapKey()

        if (file.exists()) {
            val data = file.readBytes()
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, wrapKey, GCMParameterSpec(128, data.copyOfRange(0, IV_LEN)))
            return cipher.doFinal(data.copyOfRange(IV_LEN, data.size))
        }

        val dbKey = ByteArray(32).also { SecureRandom().nextBytes(it) }
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, wrapKey)
        val blob = cipher.iv + cipher.doFinal(dbKey)

        // Zapis atomowy: najpierw plik tymczasowy, potem zmiana nazwy.
        val tmp = File(file.parentFile, "$FILE_NAME.tmp")
        tmp.writeBytes(blob)
        if (!tmp.renameTo(file)) error("Nie udało się zapisać klucza bazy")
        return dbKey
    }

    /** Usuwa klucz — po tym baza jest nieczytelna (US-7.4). */
    fun destroy(context: Context) {
        File(context.noBackupFilesDir, FILE_NAME).delete()
        val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        if (ks.containsAlias(WRAP_ALIAS)) ks.deleteEntry(WRAP_ALIAS)
    }

    private fun loadOrCreateWrapKey(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (ks.getKey(WRAP_ALIAS, null) as? SecretKey)?.let { return it }

        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                WRAP_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }
}
