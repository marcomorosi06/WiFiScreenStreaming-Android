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
package com.cuscus.wifiscreenstreaming.core

import org.bouncycastle.crypto.params.Ed25519PrivateKeyParameters
import org.bouncycastle.crypto.params.Ed25519PublicKeyParameters
import org.bouncycastle.crypto.signers.Ed25519Signer
import java.io.File
import java.security.SecureRandom

/**
 * Keeps the identity key encrypted at rest with what the system offers:
 * the Android Keystore, DPAPI on Windows, the Keychain on macOS, the
 * Secret Service on Linux. The platform provides it; the core only knows
 * this interface. Without one the key stays in a file only its owner may
 * read, as before.
 */
interface WssKeyVault {

    /** What protects the key, as the privacy page says it. */
    val label: String

    /** Which vault sealed a file: stored in it, so another one never tries to open it. */
    val id: Int

    /** Encrypts with a key that stays with the system. Throws when it cannot. */
    fun seal(plain: ByteArray): ByteArray

    /** The plain bytes again. Throws when they cannot be recovered. */
    fun open(sealed: ByteArray): ByteArray

    /** Removes whatever the vault keeps for this program: used when everything is erased. */
    fun forget() {}
}

class WssIdentity private constructor(
    private val secret: Ed25519PrivateKeyParameters,
    /** The vault that protects the key on disk, or null when it is a plain owner-only file. */
    val protectedBy: String?
) {

    val publicKey: ByteArray = secret.generatePublicKey().encoded

    val fingerprint: String get() = fingerprintOf(publicKey)

    fun sign(data: ByteArray): ByteArray {
        val signer = Ed25519Signer()
        signer.init(true, secret)
        signer.update(data, 0, data.size)
        return signer.generateSignature()
    }

    companion object {

        const val KEY_SIZE = 32
        const val SIGNATURE_SIZE = 64

        fun fingerprintOf(publicKey: ByteArray): String =
            WssCrypto.sha256(publicKey)
                .copyOf(8)
                .joinToString(":") { "%02X".format(it) }

        fun verify(publicKey: ByteArray, data: ByteArray, signature: ByteArray): Boolean {
            if (publicKey.size != KEY_SIZE || signature.size != SIGNATURE_SIZE) return false
            return runCatching {
                val verifier = Ed25519Signer()
                verifier.init(false, Ed25519PublicKeyParameters(publicKey, 0))
                verifier.update(data, 0, data.size)
                verifier.verifySignature(signature)
            }.getOrDefault(false)
        }

        // A sealed file: "WSSK", a format version, the vault's id, then what the vault made.
        private val SEALED_MAGIC = byteArrayOf(0x57, 0x53, 0x53, 0x4B)
        private const val SEALED_VERSION = 1
        private const val SEALED_HEADER = 6

        /**
         * The key in the file, or a new one written there. With a vault the
         * key is sealed by it; a plain key from an older version is sealed
         * the first time a vault is there. A file that is there but cannot
         * be a key is never replaced in silence: that would quietly turn
         * this device into a stranger for everything it paired with.
         */
        fun loadOrCreate(file: File, vault: WssKeyVault? = null): WssIdentity {
            if (file.exists()) {
                val stored = try {
                    file.readBytes()
                } catch (e: Exception) {
                    throw WssProtocolException("the identity file cannot be read (${file.path}): ${e.message}")
                }
                try {
                    if (isSealed(stored)) return openSealed(file, stored, vault)
                    if (stored.size != KEY_SIZE) {
                        throw WssProtocolException(
                            "the identity file is damaged (${file.path}): delete it to start over, paired devices will have to pair again"
                        )
                    }
                    // A plain key from before: sealed now, if the system can.
                    val protection = vault?.let { v -> if (writeSealed(file, stored, v)) v.label else null }
                    return WssIdentity(Ed25519PrivateKeyParameters(stored, 0), protection)
                } finally {
                    WssCrypto.wipe(stored)
                }
            }

            val material = ByteArray(KEY_SIZE)
            SecureRandom().nextBytes(material)
            try {
                val protection = vault?.let { v -> if (writeSealed(file, material, v)) v.label else null }
                if (protection == null) PrivateFile.write(file, material)
                return WssIdentity(Ed25519PrivateKeyParameters(material, 0), protection)
            } catch (e: WssProtocolException) {
                throw e
            } catch (e: Exception) {
                throw WssProtocolException("the identity could not be saved (${file.path}): ${e.message}")
            } finally {
                WssCrypto.wipe(material)
            }
        }

        private fun isSealed(stored: ByteArray): Boolean =
            stored.size > SEALED_HEADER && (0 until 4).all { stored[it] == SEALED_MAGIC[it] }

        private fun openSealed(file: File, stored: ByteArray, vault: WssKeyVault?): WssIdentity {
            if (stored[4].toInt() != SEALED_VERSION) {
                throw WssProtocolException("the identity file (${file.path}) was written by a newer version of the program")
            }
            val by = stored[5].toInt() and 0xFF
            if (vault == null || vault.id != by) {
                throw WssProtocolException(
                    "the identity (${file.path}) is protected by a keystore of this system that is not reachable now: " +
                        "the key cannot be used without it"
                )
            }
            val plain = try {
                vault.open(stored.copyOfRange(SEALED_HEADER, stored.size))
            } catch (e: Exception) {
                throw WssProtocolException("the identity (${file.path}) could not be unlocked by ${vault.label}: ${e.message}")
            }
            try {
                if (plain.size != KEY_SIZE) throw WssProtocolException("the identity (${file.path}) is damaged")
                return WssIdentity(Ed25519PrivateKeyParameters(plain, 0), vault.label)
            } finally {
                WssCrypto.wipe(plain)
            }
        }

        /** Seals the key and writes it. False when the vault could not seal it: the caller keeps a plain file. */
        private fun writeSealed(file: File, material: ByteArray, vault: WssKeyVault): Boolean {
            val sealed = try {
                vault.seal(material)
            } catch (e: Exception) {
                return false
            }
            // The vault must give the key back before the plain copy is replaced.
            val back = runCatching { vault.open(sealed) }.getOrNull()
            val same = back != null && back.contentEquals(material)
            back?.let { WssCrypto.wipe(it) }
            if (!same) return false
            val out = ByteArray(SEALED_HEADER + sealed.size)
            SEALED_MAGIC.copyInto(out, 0)
            out[4] = SEALED_VERSION.toByte()
            out[5] = vault.id.toByte()
            sealed.copyInto(out, SEALED_HEADER)
            return try {
                PrivateFile.write(file, out)
                true
            } catch (e: Exception) {
                false
            }
        }
    }
}

/**
 * Files only their owner may read. The content is written to a new file
 * that is private from the moment it exists, and then moved over the old
 * one: there is never an instant in which someone else on the machine could
 * open it, and never half a file.
 */
object PrivateFile {

    fun write(file: File, bytes: ByteArray) {
        val target = file.absoluteFile
        val folder = target.parentFile ?: throw java.io.IOException("no folder for ${file.path}")
        if (!folder.isDirectory) {
            if (!folder.mkdirs() && !folder.isDirectory) throw java.io.IOException("cannot create ${folder.path}")
            ownerOnlyFolder(folder)
        }

        sweep(folder)
        val temp = createPrivate(folder)
        try {
            java.io.FileOutputStream(temp).use { out ->
                out.write(bytes)
                out.flush()
                runCatching { out.fd.sync() }
            }
            try {
                java.nio.file.Files.move(
                    temp.toPath(), target.toPath(),
                    java.nio.file.StandardCopyOption.ATOMIC_MOVE,
                    java.nio.file.StandardCopyOption.REPLACE_EXISTING
                )
            } catch (e: java.nio.file.AtomicMoveNotSupportedException) {
                java.nio.file.Files.move(temp.toPath(), target.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING)
            }
        } finally {
            if (temp.exists()) runCatching { temp.delete() }
        }
    }

    /** Removes what an interrupted write may have left behind. */
    fun sweep(folder: File) {
        runCatching {
            folder.listFiles()?.forEach {
                if (it.isFile && it.name.startsWith(TEMP_PREFIX) && it.name.endsWith(TEMP_SUFFIX)) it.delete()
            }
        }
    }

    private const val TEMP_PREFIX = ".wfss-"
    private const val TEMP_SUFFIX = ".tmp"

    private fun createPrivate(folder: File): File {
        val posix = runCatching {
            java.nio.file.Files.getFileAttributeView(folder.toPath(), java.nio.file.attribute.PosixFileAttributeView::class.java) != null
        }.getOrDefault(false)

        if (posix) {
            val onlyOwner = java.nio.file.attribute.PosixFilePermissions.asFileAttribute(
                java.nio.file.attribute.PosixFilePermissions.fromString("rw-------")
            )
            return java.nio.file.Files.createTempFile(folder.toPath(), TEMP_PREFIX, TEMP_SUFFIX, onlyOwner).toFile()
        }

        // No POSIX permissions here (Windows): the file is created empty,
        // its access list is cut down to the owner, and only then filled.
        val made = java.nio.file.Files.createTempFile(folder.toPath(), TEMP_PREFIX, TEMP_SUFFIX).toFile()
        ownerOnlyAcl(made)
        return made
    }

    private fun ownerOnlyAcl(file: File) {
        runCatching {
            val view = java.nio.file.Files.getFileAttributeView(
                file.toPath(), java.nio.file.attribute.AclFileAttributeView::class.java
            ) ?: return
            val entry = java.nio.file.attribute.AclEntry.newBuilder()
                .setType(java.nio.file.attribute.AclEntryType.ALLOW)
                .setPrincipal(view.owner)
                .setPermissions(*java.nio.file.attribute.AclEntryPermission.values())
                .build()
            view.acl = listOf(entry)
        }.onFailure {
            runCatching {
                file.setReadable(false, false)
                file.setReadable(true, true)
                file.setWritable(false, false)
                file.setWritable(true, true)
            }
        }
    }

    private fun ownerOnlyFolder(folder: File) {
        runCatching {
            val view = java.nio.file.Files.getFileAttributeView(
                folder.toPath(), java.nio.file.attribute.PosixFileAttributeView::class.java
            ) ?: return
            view.setPermissions(java.nio.file.attribute.PosixFilePermissions.fromString("rwx------"))
        }
    }
}
