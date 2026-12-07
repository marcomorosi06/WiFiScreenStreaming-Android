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

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.FileDescriptor
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/*
 * O_CLOEXEC: OsConstants has it from API 27 only, the flag itself exists in
 * every Linux kernel Android runs on, with the same value on every ABI
 * (02000000, as bionic's fcntl.h defines it). From API 27 the constant of the
 * system is used.
 */
private val O_CLOEXEC: Int =
    if (android.os.Build.VERSION.SDK_INT >= 27) OsConstants.O_CLOEXEC else 0x80000

/*
 * Module: app/archive-key (Android)
 *
 * K_arch, the key of the archive of WFSS, as section 6.2 of the
 * specification keeps it on Android: 32 random bytes, wrapped with an
 * AES-256-GCM key of the Android Keystore (alias wfss-archive-wrap, not
 * exportable, in StrongBox where the device has it), and written to
 * `archive.key` in the directory of the archive:
 *
 *   57 46 53 53 4B 45 59 31 ("WFSSKEY1") | IV (12, chosen by the Keystore) |
 *   ciphertext of K_arch with its tag (32 + 16)            = 68 bytes
 *
 * A key that does not unwrap stops WFSS, which says why: a new key is
 * never made in its place, because that would erase the pairs in silence.
 * The file is written as section 6.1 writes every file of the directory:
 * a temporary `archive.tmp.<16 hex digits>`, mode 0600, opened with
 * O_NOFOLLOW, synced, then renamed.
 *
 * The wrapping key is not bound to the screen lock: sharing must keep
 * working while the screen is off, and the Keystore would refuse it then.
 */
object ArchiveKey {

    const val LABEL = "the Android Keystore (secure hardware when the device has it)"

    private const val PROVIDER = "AndroidKeyStore"
    private const val ALIAS = "wfss-archive-wrap"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"
    private const val FILE = "archive.key"
    private const val IV_SIZE = 12
    private const val TAG_BITS = 128
    private const val KEY_SIZE = 32
    private const val FILE_SIZE = 8 + IV_SIZE + KEY_SIZE + TAG_BITS / 8
    private val MAGIC = byteArrayOf(0x57, 0x46, 0x53, 0x53, 0x4B, 0x45, 0x59, 0x31)

    /** The directory of the archive (section 6.1). */
    fun dir(context: Context): File = context.applicationContext.noBackupFilesDir

    /**
     * K_arch: unwrapped from `archive.key`, or made with the first archive.
     * The caller erases the array once the host has it.
     */
    fun load(context: Context): ByteArray {
        val dir = dir(context)
        val keyFile = File(dir, FILE)
        val archive = File(dir, "archive")
        if (!exists(keyFile)) {
            if (exists(archive)) {
                throw IllegalStateException(
                    "the archive exists but its key ($FILE) is missing: it cannot be read. " +
                        "Nothing was erased; erasing everything in Settings starts again with no pairs."
                )
            }
            return create(dir)
        }
        val sealed = readFile(keyFile)
        try {
            if (sealed.size != FILE_SIZE || !sealed.copyOfRange(0, 8).contentEquals(MAGIC)) {
                throw IllegalStateException("$FILE is not a key of the archive of WFSS")
            }
            val wrap = wrapKey(create = false)
                ?: throw IllegalStateException("the Keystore no longer holds the key that wrapped the archive key")
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, wrap, GCMParameterSpec(TAG_BITS, sealed, 8, IV_SIZE))
            val key = try {
                cipher.doFinal(sealed, 8 + IV_SIZE, KEY_SIZE + TAG_BITS / 8)
            } catch (e: Exception) {
                throw IllegalStateException("the archive key does not unwrap with the Keystore of this device")
            }
            if (key.size != KEY_SIZE) {
                key.fill(0)
                throw IllegalStateException("the archive key has the wrong size")
            }
            return key
        } finally {
            sealed.fill(0)
        }
    }

    private fun create(dir: File): ByteArray {
        val key = ByteArray(KEY_SIZE)
        SecureRandom().nextBytes(key)
        try {
            val wrap = wrapKey(create = true) ?: throw IllegalStateException("the Keystore made no key")
            val cipher = Cipher.getInstance(TRANSFORMATION)
            // The Keystore chooses the IV itself: it refuses one from outside.
            cipher.init(Cipher.ENCRYPT_MODE, wrap)
            val iv = cipher.iv ?: throw IllegalStateException("the Keystore gave no IV")
            if (iv.size != IV_SIZE) throw IllegalStateException("the Keystore gave an IV of ${iv.size} bytes")
            val body = cipher.doFinal(key)
            val out = MAGIC + iv + body
            try {
                if (out.size != FILE_SIZE) throw IllegalStateException("the wrapped key has ${out.size} bytes")
                writeAtomically(dir, FILE, out)
            } finally {
                out.fill(0)
                body.fill(0)
            }
            return key
        } catch (e: Exception) {
            key.fill(0)
            throw e
        }
    }

    /** Deletes the wrapping key and the wrapped key: the archive can never be opened again. */
    fun forget(context: Context) {
        val f = File(dir(context), FILE)
        runCatching { if (exists(f)) overwrite(f) }
        runCatching { f.delete() }
        runCatching { keyStore().deleteEntry(ALIAS) }
    }

    /** Where the wrapping key lives, for the privacy page. */
    fun where(): String = runCatching {
        val key = wrapKey(create = false) ?: return@runCatching "not made yet"
        val factory = javax.crypto.SecretKeyFactory.getInstance(key.algorithm, PROVIDER)
        val info = factory.getKeySpec(key, android.security.keystore.KeyInfo::class.java) as android.security.keystore.KeyInfo
        @Suppress("DEPRECATION")
        val hardware = info.isInsideSecureHardware
        when {
            Build.VERSION.SDK_INT >= 31 && info.securityLevel == KeyProperties.SECURITY_LEVEL_STRONGBOX -> "StrongBox"
            Build.VERSION.SDK_INT >= 31 && info.securityLevel == KeyProperties.SECURITY_LEVEL_TRUSTED_ENVIRONMENT -> "the trusted environment (TEE)"
            hardware -> "secure hardware"
            else -> "software only on this device"
        }
    }.getOrDefault("unknown")

    // ----------------------------------------------------------- Keystore

    private fun keyStore(): KeyStore = KeyStore.getInstance(PROVIDER).apply { load(null) }

    private fun wrapKey(create: Boolean): SecretKey? {
        (keyStore().getKey(ALIAS, null) as? SecretKey)?.let { return it }
        if (!create) return null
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

    // -------------------------------------------------------------- files

    private fun exists(f: File): Boolean = try {
        Os.lstat(f.path)
        true
    } catch (e: ErrnoException) {
        if (e.errno == OsConstants.ENOENT) false else throw e
    }

    private fun readFile(f: File): ByteArray {
        val fd = Os.open(f.path, OsConstants.O_RDONLY or OsConstants.O_NOFOLLOW or O_CLOEXEC, 0)
        try {
            val st = Os.fstat(fd)
            if (!OsConstants.S_ISREG(st.st_mode)) throw IllegalStateException("${f.name} is not a regular file")
            if (st.st_size != FILE_SIZE.toLong()) throw IllegalStateException("${f.name} has ${st.st_size} bytes, not $FILE_SIZE")
            val out = ByteArray(FILE_SIZE)
            var at = 0
            while (at < out.size) {
                val n = Os.read(fd, out, at, out.size - at)
                if (n <= 0) throw IllegalStateException("${f.name} could not be read")
                at += n
            }
            return out
        } finally {
            runCatching { Os.close(fd) }
        }
    }

    private fun writeAtomically(dir: File, name: String, data: ByteArray) {
        if (!dir.isDirectory && !dir.mkdirs()) throw IllegalStateException("the directory of the archive cannot be made")
        val suffix = ByteArray(8).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }
        val tmp = File(dir, "archive.tmp.$suffix")
        val fd = Os.open(
            tmp.path,
            OsConstants.O_WRONLY or OsConstants.O_CREAT or OsConstants.O_EXCL or OsConstants.O_NOFOLLOW or O_CLOEXEC,
            0x180 // 0600
        )
        try {
            writeAll(fd, data)
            Os.fsync(fd)
        } catch (e: Exception) {
            runCatching { Os.close(fd) }
            runCatching { tmp.delete() }
            throw e
        }
        Os.close(fd)
        Os.rename(tmp.path, File(dir, name).path)
        runCatching {
            val d = Os.open(dir.path, OsConstants.O_RDONLY or O_CLOEXEC, 0)
            try {
                Os.fsync(d)
            } finally {
                Os.close(d)
            }
        }
    }

    private fun writeAll(fd: FileDescriptor, data: ByteArray) {
        var at = 0
        while (at < data.size) {
            val n = Os.write(fd, data, at, data.size - at)
            if (n <= 0) throw IllegalStateException("the key of the archive could not be written")
            at += n
        }
    }

    /** Zeros over the contents before a file goes: what is erased is not left on the flash as it was. */
    fun overwrite(f: File) {
        val size = f.length().coerceAtMost(1L shl 20).toInt()
        val fd = Os.open(f.path, OsConstants.O_WRONLY or OsConstants.O_NOFOLLOW or O_CLOEXEC, 0)
        try {
            writeAll(fd, ByteArray(size))
            Os.fsync(fd)
        } finally {
            Os.close(fd)
        }
    }
}
