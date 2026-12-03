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

import java.net.Inet6Address
import java.net.InetAddress
import java.net.NetworkInterface

/**
 * Which network interfaces count as the local network for this program.
 * The platform decides, because it knows which interfaces are Wi-Fi,
 * Ethernet, a USB link or a hotspot and which are a VPN, a container
 * bridge, an overlay network or mobile data; the core only asks.
 */
fun interface WfssLinks {
    fun allows(nif: NetworkInterface): Boolean
}

/**
 * Local network guard. The application must never talk to the Internet:
 * every peer address goes through here before a socket touches it.
 *
 * Only literal addresses are accepted, so no DNS query ever leaves the
 * machine, and only private, link-local and loopback ranges pass.
 */
object Lan {

    const val REFUSAL = "only local network addresses are allowed (10.x, 172.16-31.x, 192.168.x, 169.254.x)"

    fun isLocal(address: InetAddress?): Boolean {
        val raw = address?.address ?: return false
        return when (raw.size) {
            4 -> localV4(raw, 0)
            16 -> localV6(raw)
            else -> false
        }
    }

    private fun localV4(b: ByteArray, at: Int): Boolean {
        val a0 = b[at].toInt() and 0xFF
        val a1 = b[at + 1].toInt() and 0xFF
        return a0 == 10 ||
            a0 == 127 ||
            (a0 == 172 && a1 in 16..31) ||
            (a0 == 192 && a1 == 168) ||
            (a0 == 169 && a1 == 254)
    }

    private fun localV6(b: ByteArray): Boolean {
        var mapped = true
        for (i in 0 until 10) if (b[i].toInt() != 0) mapped = false
        if (mapped && (b[10].toInt() and 0xFF) == 0xFF && (b[11].toInt() and 0xFF) == 0xFF) {
            return localV4(b, 12)
        }

        var loopback = true
        for (i in 0 until 15) if (b[i].toInt() != 0) loopback = false
        if (loopback && b[15].toInt() == 1) return true

        val b0 = b[0].toInt() and 0xFF
        val b1 = b[1].toInt() and 0xFF
        if (b0 == 0xFE && (b1 and 0xC0) == 0x80) return true
        if ((b0 and 0xFE) == 0xFC) return true
        return false
    }

    // Interfaces that are never the local network, by the names systems give
    // them: loopback, VPNs and tunnels, container and VM bridges, overlay
    // networks, mobile data. A private address on one of them is somebody
    // else's network (a company VPN, a carrier's 10.x), not this room.
    private val NOT_LAN_NAMES = listOf(
        "lo", "tun", "tap", "wg", "ppp", "utun", "ipsec", "gif", "stf", "awdl", "llw", "anpi",
        "docker", "br-", "veth", "virbr", "vmnet", "vboxnet", "vnic", "lxc", "lxd", "incus", "podman",
        "cni", "flannel", "cali", "kube", "dummy", "ifb", "bridge1",
        "zt", "tailscale", "ham", "nordlynx", "nebula", "mullvad", "proton", "cscotun", "gpd",
        "rmnet", "ccmni", "pdp", "wwan", "clat", "v4-"
    )

    private val NOT_LAN_WORDS = listOf(
        "virtual", "vpn", "tunnel", "tap-", "wireguard", "zerotier", "tailscale", "hyper-v", "vmware",
        "virtualbox", "docker", "wsl", "loopback", "pseudo", "teredo", "isatap", "6to4", "miniport",
        "anyconnect", "fortinet", "openvpn", "hamachi", "npcap", "cellular", "mobile broadband"
    )

    /** True when the interface's names say it is not the local network. */
    fun notLanByName(name: String?, displayName: String?): Boolean {
        val n = name?.lowercase() ?: ""
        val d = displayName?.lowercase() ?: ""
        if (NOT_LAN_NAMES.any { n.startsWith(it) }) return true
        return NOT_LAN_WORDS.any { d.contains(it) || n.contains(it) }
    }

    /**
     * The rule every platform starts from: an interface that is up, is not
     * loopback, not point to point, not a sub-interface, and whose name is
     * not one of a VPN, a bridge, an overlay network or mobile data.
     */
    val PHYSICAL = WfssLinks { nif ->
        runCatching {
            nif.isUp && !nif.isLoopback && !nif.isPointToPoint && !nif.isVirtual &&
                !notLanByName(nif.name, nif.displayName)
        }.getOrDefault(false)
    }

    /**
     * The IPv4 addresses of this device on the allowed interfaces, with
     * their prefix. IPv6 is left out: what is shown to the person is IPv4,
     * and nothing listens where the person cannot see it.
     */
    fun localAddresses(links: WfssLinks): List<java.net.InterfaceAddress> {
        val out = ArrayList<java.net.InterfaceAddress>()
        val interfaces = runCatching { NetworkInterface.getNetworkInterfaces() }.getOrNull() ?: return out
        for (nif in interfaces) {
            if (!runCatching { links.allows(nif) }.getOrDefault(false)) continue
            for (entry in nif.interfaceAddresses) {
                val address = entry.address ?: continue
                if (address.address.size != 4) continue
                if (!isLocal(address)) continue
                out.add(entry)
            }
        }
        return out
    }

    /** True when peer is inside the subnet of one of the allowed interfaces: on the same link as this device. */
    fun sameLink(peer: InetAddress?, links: WfssLinks): Boolean {
        val raw = peer?.address ?: return false
        if (raw.size != 4 || !isLocal(peer)) return false
        return localAddresses(links).any { inPrefix(raw, it.address.address, it.networkPrefixLength.toInt()) }
    }

    private fun inPrefix(a: ByteArray, b: ByteArray, bits: Int): Boolean {
        if (a.size != b.size || bits < 0 || bits > a.size * 8) return false
        var left = bits
        var i = 0
        while (left > 0) {
            val mask = if (left >= 8) 0xFF else (0xFF shl (8 - left)) and 0xFF
            if ((a[i].toInt() and mask) != (b[i].toInt() and mask)) return false
            left -= 8
            i++
        }
        return true
    }

    /**
     * Turns a literal address into an InetAddress without ever asking a
     * resolver. Host names give null: resolving one could send a query to a
     * DNS server on the Internet.
     */
    fun parse(text: String?): InetAddress? {
        val value = text?.trim() ?: return null
        if (value.isEmpty()) return null
        val unwrapped = if (value.startsWith("[") && value.endsWith("]")) {
            value.substring(1, value.length - 1)
        } else {
            value
        }
        if (unwrapped.indexOf(':') >= 0) return parseV6(unwrapped)
        val v4 = parseV4(unwrapped) ?: return null
        return runCatching { InetAddress.getByAddress(v4) }.getOrNull()
    }

    /** A local literal address, or an exception that says why it was refused. */
    fun require(text: String?): InetAddress {
        val address = parse(text)
            ?: throw IllegalArgumentException("\"${text ?: ""}\" is not a numeric address: host names are not resolved, $REFUSAL")
        if (!isLocal(address)) {
            throw IllegalArgumentException("${address.hostAddress} is not on the local network: $REFUSAL")
        }
        return address
    }

    private fun parseV4(text: String): ByteArray? {
        val parts = text.split('.')
        if (parts.size != 4) return null
        val out = ByteArray(4)
        for (i in 0 until 4) {
            val part = parts[i]
            if (part.isEmpty() || part.length > 3 || !part.all { it in '0'..'9' }) return null
            val number = part.toInt()
            if (number > 255) return null
            out[i] = number.toByte()
        }
        return out
    }

    private fun parseV6(text: String): InetAddress? {
        val percent = text.indexOf('%')
        val body = if (percent >= 0) text.substring(0, percent) else text
        val zone = if (percent >= 0) text.substring(percent + 1) else ""
        if (body.isEmpty()) return null
        for (c in body) {
            val ok = c in '0'..'9' || c in 'a'..'f' || c in 'A'..'F' || c == ':' || c == '.'
            if (!ok) return null
        }

        val gap = body.indexOf("::")
        if (gap >= 0 && body.indexOf("::", gap + 1) >= 0) return null

        fun groups(part: String): IntArray? {
            if (part.isEmpty()) return IntArray(0)
            val pieces = part.split(':')
            val out = ArrayList<Int>()
            for ((index, piece) in pieces.withIndex()) {
                if (piece.indexOf('.') >= 0) {
                    if (index != pieces.size - 1) return null
                    val v4 = parseV4(piece) ?: return null
                    out.add(((v4[0].toInt() and 0xFF) shl 8) or (v4[1].toInt() and 0xFF))
                    out.add(((v4[2].toInt() and 0xFF) shl 8) or (v4[3].toInt() and 0xFF))
                } else {
                    if (piece.isEmpty() || piece.length > 4) return null
                    out.add(piece.toInt(16))
                }
            }
            return out.toIntArray()
        }

        val all = IntArray(8)
        if (gap >= 0) {
            val head = groups(body.substring(0, gap)) ?: return null
            val tail = groups(body.substring(gap + 2)) ?: return null
            if (head.size + tail.size > 7) return null
            for (i in head.indices) all[i] = head[i]
            for (i in tail.indices) all[8 - tail.size + i] = tail[i]
        } else {
            val whole = groups(body) ?: return null
            if (whole.size != 8) return null
            for (i in 0 until 8) all[i] = whole[i]
        }

        val bytes = ByteArray(16)
        for (i in 0 until 8) {
            bytes[i * 2] = (all[i] ushr 8).toByte()
            bytes[i * 2 + 1] = all[i].toByte()
        }

        return runCatching {
            when {
                zone.isEmpty() -> InetAddress.getByAddress(bytes)
                zone.all { it in '0'..'9' } -> Inet6Address.getByAddress(null, bytes, zone.toInt())
                else -> {
                    val nif = NetworkInterface.getByName(zone)
                    if (nif != null) Inet6Address.getByAddress(null, bytes, nif) else InetAddress.getByAddress(bytes)
                }
            }
        }.getOrNull()
    }
}
