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
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import com.cuscus.wifiscreenstreaming.core.Lan
import com.cuscus.wifiscreenstreaming.core.WssText
import java.net.NetworkInterface

/*
 * Module: app/discovery (Android)
 *
 * Lists transmitters announced on the local network with mDNS, while the
 * home screen is open. What a transmitter announces is somebody else's
 * text: names are cleaned, only numeric addresses of the local network are
 * kept, this device's own addresses are left out, and the list has an end.
 * Nothing found is stored.
 */

const val SERVICE_TYPE = "_wfss._tcp."

private const val REANNOUNCE_MS = 4000L
private const val RESTART_DELAY_MS = 350L
private const val MAX_FOUND = 64

/** A transmitter seen on the local network. */
data class Found(val name: String, val host: String, val port: Int)

class Discovery(
    context: Context,
    private val onFound: (Found) -> Unit,
    private val onLost: (String) -> Unit = {},
    private val onStatus: (String) -> Unit
) {

    private val nsd = context.applicationContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val handler = android.os.Handler(android.os.Looper.getMainLooper())

    private val lock = Any()
    private val queue = ArrayDeque<NsdServiceInfo>()
    private var resolving = false
    private var listener: NsdManager.DiscoveryListener? = null
    private val publishedAt = HashMap<String, Long>()
    private val keyOfService = HashMap<String, String>()

    fun start() {
        if (listener != null) return
        synchronized(lock) {
            publishedAt.clear()
            keyOfService.clear()
        }
        val discoveryListener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(type: String) = onStatus("looking for transmitters on the local network")

            override fun onServiceFound(info: NsdServiceInfo) {
                synchronized(lock) {
                    // Anyone on the network can announce as many as it likes: the queue has an end too.
                    if (queue.size < MAX_FOUND) queue.add(info)
                }
                pump()
            }

            override fun onServiceLost(info: NsdServiceInfo) {
                val name = info.serviceName ?: return
                val key = synchronized(lock) { keyOfService.remove(name)?.also { publishedAt.remove(it) } } ?: return
                onLost(key)
            }

            override fun onDiscoveryStopped(type: String) = Unit

            override fun onStartDiscoveryFailed(type: String, code: Int) {
                onStatus("discovery did not start (code $code)")
                listener = null
            }

            override fun onStopDiscoveryFailed(type: String, code: Int) {
                listener = null
            }
        }
        listener = discoveryListener
        runCatching {
            nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, discoveryListener)
        }.onFailure {
            listener = null
            onStatus("discovery unavailable: ${it.message}")
        }
    }

    fun stop() {
        handler.removeCallbacksAndMessages(null)
        val current = listener ?: return
        listener = null
        runCatching { nsd.stopServiceDiscovery(current) }
        synchronized(lock) { queue.clear() }
    }

    fun refresh() {
        val current = listener
        if (current == null) {
            start()
            return
        }
        listener = null
        runCatching { nsd.stopServiceDiscovery(current) }
        synchronized(lock) { queue.clear() }
        handler.postDelayed({ start() }, RESTART_DELAY_MS)
    }

    private fun pump() {
        val next: NsdServiceInfo
        synchronized(lock) {
            if (resolving) return
            next = queue.removeFirstOrNull() ?: return
            resolving = true
        }
        @Suppress("DEPRECATION")
        nsd.resolveService(next, object : NsdManager.ResolveListener {
            override fun onResolveFailed(info: NsdServiceInfo, code: Int) {
                synchronized(lock) { resolving = false }
                pump()
            }

            override fun onServiceResolved(info: NsdServiceInfo) {
                synchronized(lock) { resolving = false }
                publish(info)
                pump()
            }
        })
    }

    /** The addresses of this device, so it does not list itself. Any family, as NSD may resolve either. */
    private fun own(): Set<String> = runCatching {
        NetworkInterface.getNetworkInterfaces().toList()
            .flatMap { it.inetAddresses.toList() }
            .mapNotNull { it.hostAddress?.substringBefore('%') }
            .toSet()
    }.getOrDefault(emptySet())

    private fun publish(info: NsdServiceInfo) {
        @Suppress("DEPRECATION")
        val host = info.host ?: return
        // Only literal addresses of the local network are ever listed or dialled.
        if (!Lan.isLocal(host)) return
        if (host.address.size != 4) return
        val address = host.hostAddress ?: return
        if (address in own()) return
        if (info.port !in 1..65535) return
        val key = "$address:${info.port}"
        val now = System.currentTimeMillis()
        synchronized(lock) {
            val previous = publishedAt[key]
            if (previous != null && now - previous < REANNOUNCE_MS) return
            if (publishedAt.size >= MAX_FOUND && previous == null) return
            publishedAt[key] = now
            info.serviceName?.let { keyOfService[it] = key }
        }
        fun attribute(name: String): String =
            runCatching { info.attributes[name]?.toString(Charsets.UTF_8) ?: "" }.getOrDefault("")

        val name = WssText.clean(attribute("name")).ifBlank { WssText.clean(info.serviceName) }.ifBlank { address }
        onFound(Found(name = name, host = address, port = info.port))
    }
}
