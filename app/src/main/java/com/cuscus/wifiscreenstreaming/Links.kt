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
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.SystemClock
import com.cuscus.wifiscreenstreaming.core.Lan
import com.cuscus.wifiscreenstreaming.core.WfssLinks
import java.net.NetworkInterface

/*
 * Module: app/network (Android)
 *
 * The local network of this device: Wi-Fi, Ethernet, the hotspot and USB
 * tethering. Never mobile data, even when the carrier gives a private 10.x
 * address (CGNAT: strangers of the same carrier would be "local"), and
 * never a VPN. Android says which interfaces are which; the shared rule
 * adds the names that are never the local network.
 */
class AndroidLinks(context: Context) : WfssLinks {

    private val connectivity = context.applicationContext.getSystemService(ConnectivityManager::class.java)

    @Volatile
    private var excluded: Set<String> = emptySet()

    @Volatile
    private var checkedAt = 0L

    override fun allows(nif: NetworkInterface): Boolean {
        if (!Lan.PHYSICAL.allows(nif)) return false
        return nif.name !in excludedNow()
    }

    /** Interfaces Android reports as mobile data or a VPN, looked up at most every 2 s. */
    private fun excludedNow(): Set<String> {
        val now = SystemClock.elapsedRealtime()
        if (now - checkedAt < 2_000L) return excluded
        val out = HashSet<String>()
        val manager = connectivity
        if (manager != null) {
            @Suppress("DEPRECATION")
            for (network in runCatching { manager.allNetworks }.getOrDefault(emptyArray())) {
                val caps = runCatching { manager.getNetworkCapabilities(network) }.getOrNull() ?: continue
                val mobile = caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)
                val vpn = caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) ||
                    !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                if (!mobile && !vpn) continue
                runCatching { manager.getLinkProperties(network)?.interfaceName }.getOrNull()?.let { out.add(it) }
            }
        }
        excluded = out
        checkedAt = now
        return out
    }
}
