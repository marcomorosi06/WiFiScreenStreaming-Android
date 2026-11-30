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

import java.io.File
import java.util.Base64

/**
 * A paired device: its identity key and the name it gave. Nothing else is
 * kept about it, on purpose: no address, no dates, no count of sessions.
 */
data class Device(
    val publicKey: ByteArray,
    val name: String
) {

    val fingerprint: String get() = WssIdentity.fingerprintOf(publicKey)

    override fun equals(other: Any?): Boolean =
        other is Device && publicKey.contentEquals(other.publicKey)

    override fun hashCode(): Int = publicKey.contentHashCode()

    override fun toString(): String = "$name  $fingerprint"
}

class WssDevices(private val file: File) {

    private val lock = Any()
    private val entries = LinkedHashMap<String, Device>()
    private var retired = false

    /** Why the list could not be written the last time it changed, or null when the file is up to date. */
    @Volatile
    var problem: String? = null
        private set

    init {
        load()
    }

    fun all(): List<Device> = synchronized(lock) { entries.values.sortedBy { it.name.lowercase() } }

    fun isEmpty(): Boolean = synchronized(lock) { entries.isEmpty() }

    fun find(publicKey: ByteArray): Device? = synchronized(lock) { entries[key(publicKey)] }

    fun isTrusted(publicKey: ByteArray): Boolean = find(publicKey) != null

    fun remember(publicKey: ByteArray, name: String): Device = synchronized(lock) {
        val device = Device(
            publicKey = publicKey.copyOf(),
            name = clean(name)
        )
        if (!retired) {
            entries[key(publicKey)] = device
            save()
        }
        device
    }

    /**
     * After this the list is empty and never touches the disk again: used
     * when the person deletes everything, so that a pairing still in flight
     * cannot bring the file back.
     */
    fun retire() = synchronized(lock) {
        retired = true
        entries.clear()
    }

    /**
     * A known device opened a session. Nothing is recorded: when a device
     * was last here is nobody's business, and it would be a trace on disk.
     */
    @Suppress("UNUSED_PARAMETER")
    fun touch(publicKey: ByteArray) = Unit

    fun rename(publicKey: ByteArray, name: String) {
        synchronized(lock) {
            val existing = entries[key(publicKey)] ?: return
            entries[key(publicKey)] = existing.copy(name = clean(name))
            save()
        }
    }

    fun forget(publicKey: ByteArray): Boolean = synchronized(lock) {
        val removed = entries.remove(key(publicKey)) != null
        if (removed) save()
        removed
    }

    fun forgetAll() = synchronized(lock) {
        entries.clear()
        save()
    }

    private fun key(publicKey: ByteArray): String =
        Base64.getEncoder().encodeToString(publicKey)

    /** Names come from the other device: no line breaks, no tabs, nothing that could forge an entry. */
    private fun clean(name: String): String =
        WssText.clean(name.replace('\t', ' ')).ifBlank { "device" }

    private fun load() {
        if (!file.isFile) return
        var dated = false
        runCatching {
            file.readLines().forEach { line ->
                if (line.isBlank() || line.startsWith("#")) return@forEach
                val parts = line.split('\t')
                if (parts.size < 2) return@forEach
                val publicKey = runCatching { Base64.getDecoder().decode(parts[0]) }.getOrNull()
                    ?: return@forEach
                if (publicKey.size != WssIdentity.KEY_SIZE) return@forEach
                // Files written by older versions carried two dates between key and name.
                if (parts.size >= 4) dated = true
                entries[key(publicKey)] = Device(publicKey = publicKey, name = clean(parts[parts.size - 1]))
            }
        }
        // Rewrite at once, so the dates an older version left behind are gone.
        if (dated) save()
    }

    private fun save() {
        if (retired) return
        val text = buildString {
            appendLine("# paired devices: public key base64, name. Nothing else is kept.")
            entries.forEach { (encoded, device) ->
                appendLine("$encoded\t${device.name}")
            }
        }
        problem = try {
            PrivateFile.write(file, text.toByteArray(Charsets.UTF_8))
            null
        } catch (e: Exception) {
            "the list of paired devices could not be written to ${file.path}: ${e.message}"
        }
    }
}

class PairingWindow(
    val pin: String = WssCrypto.randomDigits(8),
    val openedAt: Long = System.currentTimeMillis(),
    private val lifetimeMs: Long = 180_000,
    private val maxAttempts: Int = 3
) {

    private val lock = Any()
    private var attempts = 0
    private var closed = false

    val display: String get() = pin.chunked(4).joinToString("-")

    val secondsLeft: Long
        get() = ((openedAt + lifetimeMs - System.currentTimeMillis()) / 1000).coerceAtLeast(0)

    val isOpen: Boolean
        get() = synchronized(lock) { !closed && secondsLeft > 0 && attempts < maxAttempts }

    val attemptsLeft: Int get() = synchronized(lock) { (maxAttempts - attempts).coerceAtLeast(0) }

    fun claim(): String = synchronized(lock) {
        if (!isOpen) throw WssProtocolException("pairing window closed")
        attempts++
        pin
    }

    fun close() = synchronized(lock) { closed = true }
}

