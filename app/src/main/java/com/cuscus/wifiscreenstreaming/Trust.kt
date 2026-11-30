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
import com.cuscus.wifiscreenstreaming.core.WssDevices
import com.cuscus.wifiscreenstreaming.core.WssIdentity
import com.cuscus.wifiscreenstreaming.core.WssKeyVault
import java.io.File
import java.util.Base64

/*
 * Module: app/trust (Android)
 *
 * The only files of the application. Shown on the privacy page as they are.
 */

/**
 * Everything this application keeps between one run and the next, besides
 * its settings: the key that identifies this device, and the keys and names
 * of the devices it paired with. No address, no date, no history.
 *
 * The files live in the private storage of the application and are excluded
 * from every backup and device transfer (see the manifest). The identity
 * key is also sealed by the Android Keystore (KeystoreVault), so a copy of
 * the file taken off the device cannot be used anywhere else.
 */
class Trust(context: Context) {

    private val directory = File(context.applicationContext.filesDir, "wss")
    private val identityFile = File(directory, "identity.key")
    private val receiversFile = File(directory, "devices.tsv")
    private val transmittersFile = File(directory, "transmitters.tsv")
    private val lock = Any()
    private var loaded: WssIdentity? = null
    private val vault: WssKeyVault = KeystoreVault()

    /** Receivers that paired with this device and may open a verified session when it transmits. */
    val receivers: WssDevices

    /** Transmitters this device paired with, to recognise them when it receives. */
    val transmitters: WssDevices

    init {
        directory.mkdirs()
        receivers = WssDevices(receiversFile)
        transmitters = WssDevices(transmittersFile)
        migrate()
    }

    /**
     * How many transmitters and how many receivers are paired, read from
     * the files: the activity and the sharing service each hold their own
     * copy of the lists, and only the files know what the other one added.
     */
    fun pairedOnDisk(): Pair<Int, Int> = synchronized(lock) {
        val watching = runCatching { WssDevices(transmittersFile).all().size }.getOrDefault(0)
        val watched = runCatching { WssDevices(receiversFile).all().size }.getOrDefault(0)
        watching to watched
    }

    val hasIdentity: Boolean get() = synchronized(lock) { loaded != null || identityFile.isFile }

    /** The identity of this device, when one already exists. None is created just by asking. */
    fun identityOrNull(): WssIdentity? = synchronized(lock) {
        loaded ?: if (identityFile.isFile) identity() else null
    }

    /** The identity of this device, created the first time it is needed: when pairing. */
    fun identity(): WssIdentity = synchronized(lock) {
        loaded ?: WssIdentity.loadOrCreate(identityFile, vault).also { loaded = it }
    }

    /**
     * Older versions kept the paired PCs by address, with the time they
     * were last seen. The keys are carried over, the rest is deleted.
     */
    private fun migrate() {
        val old = File(directory, "servers.tsv")
        if (!old.isFile) return
        runCatching {
            old.readLines().forEach { line ->
                if (line.isBlank() || line.startsWith("#")) return@forEach
                val parts = line.split('\t')
                if (parts.size < 4) return@forEach
                val key = runCatching { Base64.getDecoder().decode(parts[1]) }.getOrNull() ?: return@forEach
                if (key.size != WssIdentity.KEY_SIZE) return@forEach
                transmitters.remember(key, parts[3])
            }
        }
        runCatching { old.delete() }
    }

    /** What is on disk right now, for the privacy page. */
    fun stored(): List<Pair<String, Boolean>> = listOf(
        "The key that identifies this device to the ones it paired with, ${protection()}" to identityFile.isFile,
        "Transmitters paired: ${transmitters.all().size} (key and name only)" to !transmitters.isEmpty(),
        "Receivers paired: ${receivers.all().size} (key and name only)" to !receivers.isEmpty()
    )

    /** How the identity key is kept, as the privacy page says it. */
    private fun protection(): String = synchronized(lock) {
        if (!identityFile.isFile && loaded == null) return@synchronized "to be sealed by the ${vault.label} when it is made"
        val by = runCatching { identityOrNull()?.protectedBy }.getOrNull()
        if (by != null) "sealed by the $by" else "in the private storage of the app, not sealed (the Keystore did not take it)"
    }

    /** Forgets every pairing, the identity of this device and the Keystore key that sealed it. */
    fun eraseAll() = synchronized(lock) {
        receivers.forgetAll()
        transmitters.forgetAll()
        loaded = null
        runCatching { identityFile.delete() }
        runCatching { directory.listFiles()?.forEach { it.delete() } }
        vault.forget()
    }
}

