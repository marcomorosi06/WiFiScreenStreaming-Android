/*
 * Copyright (c) 2026 Marco Morosi
 *
 * Licensed under the EUPL, Version 1.2 or - as soon they will be approved by
 * the European Commission - subsequent versions of the EUPL (the "Licence");
 * You may not use this work except in compliance with the Licence.
 * You may obtain a copy of the Licence at:
 *
 * https://joinup.ec.europa.eu/software/page/eupl
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the Licence is distributed on an "AS IS" basis,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the Licence for the specific language governing permissions and
 * limitations under the Licence.
 */
package com.cuscus.wifiscreenstreaming

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import com.cuscus.wifiscreenstreaming.core.WssKeyVault
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/*
 * Module: app/keystore (Android)
 *
 * The identity key of this device, encrypted at rest by the Android
 * Keystore (WssKeyVault in the core). The wrapping key is an AES-256 key
 * made inside the Keystore, in the secure hardware when the device has
 * one (StrongBox first, then the TEE): it never leaves it, not even to this
 * application, and it is bound to this application on this device.
 *
 * What it protects against: the identity file copied out of the device
 * (a rooted backup, a forensic image of the storage), which is useless
 * without the Keystore of this very device. What it does not: code running
 * inside this application can still ask the Keystore, as this module does.
 *
 * The key is not bound to the screen lock on purpose: sharing must keep
 * working while the screen is off, and the Keystore would refuse it then.
 */
class KeystoreVault : WssKeyVault {

    override val label = "Android Keystore (this device, secure hardware when available)"
    override val id = 4

    override fun seal(plain: ByteArray): ByteArray {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        // The Keystore picks a fresh random IV itself: it refuses one from outside.
        cipher.init(Cipher.ENCRYPT_MODE, key(create = true))
        cipher.updateAAD(AAD)
        val iv = cipher.iv ?: throw IllegalStateException("the Keystore gave no IV")
        if (iv.size != IV_SIZE) throw IllegalStateException("the Keystore gave an IV of ${iv.size} bytes")
        return iv + cipher.doFinal(plain)
    }

    override fun open(sealed: ByteArray): ByteArray {
        if (sealed.size < IV_SIZE + TAG_BITS / 8) throw IllegalStateException("the sealed key is too short")
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key(create = false), GCMParameterSpec(TAG_BITS, sealed, 0, IV_SIZE))
        cipher.updateAAD(AAD)
        return cipher.doFinal(sealed, IV_SIZE, sealed.size - IV_SIZE)
    }

    /** Deletes the wrapping key: whatever it sealed can never be opened again. */
    override fun forget() {
        runCatching { keyStore().deleteEntry(ALIAS) }
    }

    private fun keyStore(): KeyStore = KeyStore.getInstance(PROVIDER).apply { load(null) }

    private fun key(create: Boolean): SecretKey {
        val store = keyStore()
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        if (!create) throw IllegalStateException("the Keystore has no key for this application")
        return generate(strongBox = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P)
    }

    private fun generate(strongBox: Boolean): SecretKey {
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setKeySize(256)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setRandomizedEncryptionRequired(true)
        if (strongBox && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) spec.setIsStrongBoxBacked(true)
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER)
        return try {
            generator.init(spec.build())
            generator.generateKey()
        } catch (e: Exception) {
            // No StrongBox on this device: the TEE, which every supported device has.
            if (strongBox && isStrongBoxMissing(e)) generate(strongBox = false) else throw e
        }
    }

    private fun isStrongBoxMissing(e: Throwable): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.P &&
            generateSequence(e) { it.cause }.any { it is StrongBoxUnavailableException }

    private companion object {
        const val PROVIDER = "AndroidKeyStore"
        const val ALIAS = "wss-identity-wrap"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_SIZE = 12
        const val TAG_BITS = 128
        val AAD = "wss identity at rest v1".toByteArray(Charsets.US_ASCII)
    }
}
