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

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.SocketTimeoutException

private const val PROTOCOL_VERSION = 2
private const val MAGIC_0 = 0x57.toByte()
private const val MAGIC_1 = 0x46.toByte()
private const val HEADER_SIZE = 10
private const val MTU = 1400
private const val MAX_PAYLOAD = MTU - HEADER_SIZE

private const val MSG_MODE_PROBE = "MODE_PROBE"
private const val MSG_UNICAST = "UNICAST"
private const val MSG_HELLO = "HELLO_FROM_CLIENT"
private const val MSG_HELLO_ACK = "HELLO_ACK"
private const val MSG_INCOMPATIBLE = "WFAS_INCOMPATIBLE"
private const val MSG_BUSY = "WFAS_BUSY"
private const val MSG_PING = "PING"
private const val MSG_BYE = "BYE"
private const val MSG_CLIENT_BYE = "CLIENT_BYE"

private const val SILENCE_EVERY_MS = 20L
private const val PEER_STALE_MS = 30_000L
private const val SEND_FAILURES_BEFORE_GIVING_UP = 20

private const val OPUS_FRAMES = 960
private const val OPUS_FAILURES_BEFORE_GIVING_UP = 25
private const val CAPTURE_RETRY_MS = 3_000L

/**
 * Where the server takes its samples from: the loopback of the sound card
 * on a desktop, the playback capture on a phone.
 */
interface WfasAudioSource {

    val lastError: String

    fun start(): Boolean

    /**
     * Interleaved 16 bit samples. An empty array or null means nothing is
     * available right now; an exception means the capture is gone.
     */
    fun read(): ShortArray?

    /** Lets go of the capture and of anything it buffered. start() may be called again afterwards. */
    fun stop()
}

/**
 * Compresses 20 ms of audio into one Opus packet. Only ever used towards a
 * WiFi Screen Streaming receiver that agreed to it on its own control
 * channel: WFAS itself knows nothing about it.
 */
interface WfasPayloadEncoder {

    fun open(bitrate: Long, channels: Int, lossProtection: Boolean): Boolean

    /** Encodes exactly 960 frames of interleaved samples. Returns the packet length, or 0 on failure. */
    fun encode(pcm: ShortArray, out: ByteArray, outOffset: Int, outLimit: Int): Int

    fun close()
}

class WfasSender {

    private var seq = 0
    private var samplePos = 0L

    fun writeHeader(out: ByteArray, silence: Boolean) {
        out[0] = MAGIC_0
        out[1] = MAGIC_1
        out[2] = PROTOCOL_VERSION.toByte()
        out[3] = if (silence) 1 else 0
        out[4] = ((seq shr 8) and 0xFF).toByte()
        out[5] = (seq and 0xFF).toByte()
        out[6] = ((samplePos shr 24) and 0xFF).toByte()
        out[7] = ((samplePos shr 16) and 0xFF).toByte()
        out[8] = ((samplePos shr 8) and 0xFF).toByte()
        out[9] = (samplePos and 0xFF).toByte()
    }

    fun advance(frames: Int) {
        seq = (seq + 1) and 0xFFFF
        samplePos = (samplePos + frames) and 0xFFFFFFFFL
    }

    fun advanceSilence() {
        seq = (seq + 1) and 0xFFFF
    }

    /** Time went by without a packet: the sample position keeps counting, the sequence does not. */
    fun skip(frames: Int) {
        samplePos = (samplePos + frames) and 0xFFFFFFFFL
    }

    /** Sequence number of the last packet sent. */
    val lastSeq: Int get() = (seq - 1) and 0xFFFF

    val position: Long get() = samplePos
}

/**
 * WFAS v2 unicast server. Header, control messages, timings and version are
 * exactly those of WFAS v2: a WiFi Audio Streaming client hears this server
 * as it always did.
 *
 * Three things live outside the protocol. The payload can be told to carry
 * Opus instead of PCM, and that only happens after a WiFi Screen Streaming
 * receiver asked for it on its own control channel. A restricted server
 * serves one address only, the one a running session admitted: WFAS v2
 * without a key authenticates nobody, so by default only the receiver of
 * the session may listen. And the sound is captured only while somebody is
 * listening: with no client nothing is read from the device at all.
 */
class WfasServer(
    private val port: Int,
    private val sampleRate: Int,
    private val channels: Int,
    private val source: WfasAudioSource,
    private val onEvent: (String) -> Unit,
    private val quietHint: String = "",
    private val encoderFactory: (() -> WfasPayloadEncoder?)? = null,
    private val restricted: Boolean = false,
    /**
     * The interfaces that count as the local network. WFAS v2 is served on
     * one socket for its port, as it always was; a datagram is only looked
     * at when it comes from the subnet of one of these interfaces, so a VPN,
     * a container bridge or mobile data never reaches the server.
     */
    private val links: WfssLinks = Lan.PHYSICAL
) {

    @Volatile
    private var running = false

    private var socket: DatagramSocket? = null
    private var control: Thread? = null
    private var pump: Thread? = null
    private var keepAlive: Thread? = null

    @Volatile
    private var peer: InetAddress? = null

    // Guards who is being served: the choice of a client and the closing of
    // the door must never interleave.
    private val peerLock = Any()
    private val sourceLock = Any()

    @Volatile
    private var admitted: InetAddress? = null

    @Volatile
    private var peerPort = 0

    @Volatile
    private var peerSeenAt = 0L

    @Volatile
    private var lastPacketAt = 0L

    private val audioSender = WfasSender()
    // A monitor with wait/notify: only java.lang.Object has them.
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")
    private val payloadLock = java.lang.Object()

    @Volatile
    private var holding = false

    @Volatile
    private var held = false

    @Volatile
    private var compressed = false
    private var wantedBitrate = 0L
    private var wantedChannels = 0
    private var wantedProtection = false
    private var reopenEncoder = false
    private var encoder: WfasPayloadEncoder? = null

    @Volatile
    private var encoderBroken = false

    @Volatile
    private var clockAtUs = 0L

    @Volatile
    private var clockPosition = 0L

    @Volatile
    var generation = 0
        private set

    val isRunning: Boolean get() = running
    val hasClient: Boolean get() = peer != null

    val opusAvailable: Boolean get() = encoderFactory != null && sampleRate == 48000

    /** True once the Opus encoder gave up: the payload has to be agreed back to PCM. */
    val compressionFailed: Boolean get() = encoderBroken

    fun servingPeer(address: InetAddress): Boolean = peer == address

    /**
     * On a restricted server: the one address that may listen from now on,
     * or null to close the door again. Whoever was listening and is not
     * that address is let go at once. An open server ignores it.
     */
    fun admit(address: InetAddress?) {
        if (!restricted) return
        synchronized(peerLock) {
            admitted = address
            val current = peer
            if (current != null && current != address) dropClient("this listener is no longer allowed")
        }
    }

    private fun allowed(from: InetAddress): Boolean = !restricted || from == admitted

    private fun canTakeOver(from: InetAddress): Boolean {
        val held = peer ?: return true
        if (held == from) return true
        return System.currentTimeMillis() - peerSeenAt >= PEER_STALE_MS
    }

    /** Every WFAS session starts with a PCM payload: a new HELLO always goes back to it. */
    private fun backToPcm() {
        synchronized(payloadLock) {
            compressed = false
            holding = false
            held = false
            encoderBroken = false
            generation++
        }
    }

    fun dropClient(reason: String) {
        synchronized(peerLock) {
            val target = peer ?: return
            val sock = socket
            if (sock != null) runCatching { send(sock, target, peerPort, MSG_BYE) }
            peer = null
            backToPcm()
        }
        onEvent("audio: client slot freed ($reason)")
    }

    /**
     * Stops the audio and leaves only the standard WFAS silence frames.
     * Returns the sequence number of the last packet of the payload that
     * ends here.
     */
    fun beginSwitch(): Int {
        synchronized(payloadLock) {
            holding = true
            held = false
            val deadline = System.currentTimeMillis() + 200
            while (running && peer != null && !held && System.currentTimeMillis() < deadline) {
                payloadLock.wait(20)
            }
            return audioSender.lastSeq
        }
    }

    /** Resumes the audio with this payload: Opus when compress is true, PCM otherwise. */
    fun completeSwitch(compress: Boolean, bitrate: Long, payloadChannels: Int) {
        synchronized(payloadLock) {
            if (compress && opusAvailable) {
                wantedBitrate = bitrate
                wantedChannels = if (payloadChannels >= 2 && channels >= 2) 2 else 1
                reopenEncoder = true
                encoderBroken = false
                compressed = true
            } else {
                compressed = false
            }
            holding = false
            held = false
        }
    }

    fun protectAgainstLoss(on: Boolean) {
        synchronized(payloadLock) {
            if (wantedProtection != on) {
                wantedProtection = on
                if (compressed) reopenEncoder = true
            }
        }
    }

    /** Media clock (microseconds) and WFAS sample position of the same instant, or null when no audio flows. */
    fun clock(): LongArray? {
        val at = clockAtUs
        if (at == 0L || System.nanoTime() / 1000L - at > 1_000_000L) return null
        return longArrayOf(at, clockPosition)
    }

    fun start(): Boolean {
        if (running) return true

        val sock = try {
            DatagramSocket(port).also { it.soTimeout = 500 }
        } catch (ex: Exception) {
            onEvent("audio: port $port already in use: ${ex.message}")
            return false
        }
        socket = sock
        running = true

        onEvent("audio: WFAS v2 server on $port, $sampleRate Hz, $channels channels. Nothing is captured until someone listens.")

        control = Thread { controlLoop(sock) }.also {
            it.isDaemon = true
            it.name = "wfas-control"
            it.start()
        }
        pump = Thread {
            try {
                pumpLoop(sock)
            } catch (ex: Throwable) {
                if (running) {
                    onEvent("audio: the sender died: ${ex.javaClass.simpleName}: ${ex.message}")
                    stop()
                }
            }
        }.also {
            it.isDaemon = true
            it.name = "wfas-audio"
            it.start()
        }
        keepAlive = Thread { keepAliveLoop(sock) }.also {
            it.isDaemon = true
            it.name = "wfas-keepalive"
            it.start()
        }
        return true
    }

    fun stop() {
        if (!running) return
        running = false

        val sock = socket
        val target = peer
        if (sock != null && target != null) {
            runCatching { send(sock, target, peerPort, MSG_BYE) }
        }
        peer = null

        runCatching { sock?.close() }
        socket = null
        admitted = null
        // Waits for a capture that is just starting, then stops it. A read
        // that is blocked is not under this lock, and stopping wakes it up.
        synchronized(sourceLock) { runCatching { source.stop() } }
        synchronized(payloadLock) {
            runCatching { encoder?.close() }
            encoder = null
            compressed = false
            holding = false
            payloadLock.notifyAll()
        }
        control = null
        pump = null
        keepAlive = null
        onEvent("audio: server stopped")
    }

    private fun controlLoop(sock: DatagramSocket) {
        val buffer = ByteArray(1024)
        val packet = DatagramPacket(buffer, buffer.size)

        while (running) {
            packet.setData(buffer, 0, buffer.size)
            try {
                sock.receive(packet)
            } catch (_: SocketTimeoutException) {
                continue
            } catch (e: Exception) {
                if (running) onEvent("audio: receive interrupted: ${e.message}")
                return
            }

            val from = packet.address ?: continue
            if (!Lan.isLocal(from) || !sameLinkCached(from)) continue
            val fromPort = packet.port
            if (fromPort <= 0) continue

            // One datagram that cannot be handled must not end this thread:
            // nobody could connect any more.
            try {
                synchronized(peerLock) { handle(sock, from, fromPort, buffer, packet.length) }
            } catch (e: Exception) {
                if (running && !complained) {
                    complained = true
                    onEvent("audio: a control message could not be answered: ${e.message}")
                }
            }
        }
    }

    private var complained = false

    // The interface list is read at most once a second: a flood of datagrams
    // does not turn into a flood of interface lookups.
    private var linkCheckedAt = 0L
    private var linkVerdicts = HashMap<InetAddress, Boolean>()

    private fun sameLinkCached(from: InetAddress): Boolean {
        val now = System.currentTimeMillis()
        if (now - linkCheckedAt > 1_000L) {
            linkCheckedAt = now
            linkVerdicts = HashMap()
        }
        linkVerdicts[from]?.let { return it }
        val verdict = Lan.sameLink(from, links)
        if (linkVerdicts.size < 64) linkVerdicts[from] = verdict
        return verdict
    }

    private fun handle(sock: DatagramSocket, from: InetAddress, fromPort: Int, buffer: ByteArray, length: Int) {
        // Who may listen is a choice of this application, not of the
        // protocol: a client that is not welcome gets the standard
        // WFAS_BUSY, exactly as if the only slot were taken.
        if (!allowed(from)) {
            val probe = String(buffer, 0, minOf(length, 32), Charsets.US_ASCII)
            if (probe.startsWith(MSG_MODE_PROBE) || probe.startsWith(MSG_HELLO)) {
                send(sock, from, fromPort, MSG_BUSY)
            }
            return
        }

        val text = String(buffer, 0, length, Charsets.US_ASCII)
        val current = peer

        val sameClient = current != null && current == from && fromPort == peerPort
        if (sameClient) peerSeenAt = System.currentTimeMillis()

        when {
            text.startsWith(MSG_MODE_PROBE) -> {
                if (current == null || sameClient || canTakeOver(from)) {
                    send(sock, from, fromPort, MSG_UNICAST)
                } else {
                    send(sock, from, fromPort, MSG_BUSY)
                }
            }

            text.startsWith(MSG_HELLO) -> {
                val version = versionOf(text)
                when {
                    version != null && version != PROTOCOL_VERSION ->
                        send(sock, from, fromPort, "$MSG_INCOMPATIBLE;v=$PROTOCOL_VERSION")

                    current == null -> {
                        backToPcm()
                        peer = from
                        peerPort = fromPort
                        peerSeenAt = System.currentTimeMillis()
                        lastPacketAt = 0L
                        send(sock, from, fromPort, "$MSG_HELLO_ACK;v=$PROTOCOL_VERSION")
                        onEvent("audio: client connected ${from.hostAddress}")
                    }

                    sameClient -> {
                        backToPcm()
                        send(sock, from, fromPort, "$MSG_HELLO_ACK;v=$PROTOCOL_VERSION")
                    }

                    canTakeOver(from) -> {
                        val previous = current.hostAddress
                        backToPcm()
                        peer = from
                        peerPort = fromPort
                        peerSeenAt = System.currentTimeMillis()
                        lastPacketAt = 0L
                        send(sock, from, fromPort, "$MSG_HELLO_ACK;v=$PROTOCOL_VERSION")
                        if (current == from) {
                            onEvent("audio: ${from.hostAddress} came back on a new socket, slot handed over")
                        } else {
                            onEvent("audio: $previous went quiet, slot handed to ${from.hostAddress}")
                        }
                    }

                    else -> send(sock, from, fromPort, MSG_BUSY)
                }
            }

            text.startsWith(MSG_CLIENT_BYE) -> {
                if (sameClient) {
                    peer = null
                    backToPcm()
                    onEvent("audio: client disconnected")
                }
            }
        }
    }

    private fun pumpLoop(sock: DatagramSocket) {
        val sender = audioSender
        val packet = ByteArray(MTU)
        val bytesPerFrame = channels * 2
        val framesPerPacket = MAX_PAYLOAD / bytesPerFrame
        var sendFailures = 0
        var quietSince = 0L
        var quietReported = false

        val block = ShortArray(OPUS_FRAMES * channels)
        var blockFill = 0
        var mono: ShortArray? = null
        var encodeFailures = 0
        var wasCompressed = false
        var capturing = false
        var captureComplained = false
        var captureRetryAt = 0L

        while (running) {
            val target = peer
            if (target == null) {
                // Nobody listens: the capture is let go, so nothing is read
                // from the device and nothing waits in a buffer for the next
                // listener.
                if (capturing) {
                    capturing = false
                    synchronized(sourceLock) { runCatching { source.stop() } }
                    clockAtUs = 0L
                }
                Thread.sleep(20)
                quietSince = 0L
                quietReported = false
                blockFill = 0
                continue
            }

            if (!capturing) {
                if (System.currentTimeMillis() < captureRetryAt) {
                    Thread.sleep(20)
                    continue
                }
                val started = synchronized(sourceLock) { running && source.start() }
                if (!running) return
                if (!started) {
                    if (!captureComplained) {
                        captureComplained = true
                        onEvent("audio: capture did not start: ${source.lastError}. The listener gets silence; trying again every few seconds.")
                    }
                    captureRetryAt = System.currentTimeMillis() + CAPTURE_RETRY_MS
                    continue
                }
                capturing = true
                blockFill = 0
            }

            val pcm = try {
                source.read()
            } catch (ex: Throwable) {
                if (!running) return
                if (peer == null) continue
                if (!captureComplained) {
                    captureComplained = true
                    onEvent("audio: capture failed: ${ex.javaClass.simpleName}: ${ex.message}. The listener gets silence; trying again every few seconds.")
                }
                capturing = false
                synchronized(sourceLock) { runCatching { source.stop() } }
                captureRetryAt = System.currentTimeMillis() + CAPTURE_RETRY_MS
                continue
            }

            val now = System.currentTimeMillis()

            if (pcm == null || pcm.isEmpty()) {
                if (quietSince == 0L) quietSince = now
                if (!quietReported && now - quietSince >= 4000) {
                    quietReported = true
                    onEvent(
                        "audio: nothing captured for 4 s, sending silence. " +
                            quietHint.ifBlank { "Play something on this device to check." }
                    )
                }
                if (pcm == null) Thread.sleep(5)
                continue
            }

            quietSince = 0L
            quietReported = false
            captureComplained = false

            val totalFrames = pcm.size / channels

            if (holding) {
                sender.skip(totalFrames)
                blockFill = 0
                clockPosition = sender.position
                clockAtUs = System.nanoTime() / 1000L
                if (!held) {
                    synchronized(payloadLock) {
                        held = true
                        payloadLock.notifyAll()
                    }
                }
                continue
            }

            if (compressed) {
                if (!wasCompressed) {
                    wasCompressed = true
                    blockFill = 0
                    encodeFailures = 0
                }
                var active: WfasPayloadEncoder? = null
                var payloadChannels = 2
                synchronized(payloadLock) {
                    if (reopenEncoder || encoder == null) {
                        reopenEncoder = false
                        runCatching { encoder?.close() }
                        val made = encoderFactory?.invoke()
                        encoder = if (made != null && made.open(wantedBitrate, wantedChannels, wantedProtection)) made else null
                        if (encoder == null) encoderBroken = true
                    }
                    active = encoder
                    payloadChannels = wantedChannels
                }
                val coder = active
                if (coder == null) {
                    sender.skip(totalFrames)
                    continue
                }

                var offset = 0
                while (offset < pcm.size && running && compressed && !holding && peer === target) {
                    val take = minOf(block.size - blockFill, pcm.size - offset)
                    System.arraycopy(pcm, offset, block, blockFill, take)
                    blockFill += take
                    offset += take
                    if (blockFill < block.size) break
                    blockFill = 0

                    val input: ShortArray
                    if (payloadChannels == 1 && channels >= 2) {
                        val down = mono ?: ShortArray(OPUS_FRAMES).also { mono = it }
                        for (i in 0 until OPUS_FRAMES) {
                            down[i] = ((block[i * channels].toInt() + block[i * channels + 1].toInt()) / 2).toShort()
                        }
                        input = down
                    } else {
                        input = block
                    }

                    sender.writeHeader(packet, false)
                    val size = runCatching { coder.encode(input, packet, HEADER_SIZE, MAX_PAYLOAD) }.getOrDefault(0)
                    if (size <= 0 || size > MAX_PAYLOAD) {
                        encodeFailures++
                        sender.skip(OPUS_FRAMES)
                        if (encodeFailures == OPUS_FAILURES_BEFORE_GIVING_UP) {
                            encoderBroken = true
                            onEvent("audio: the Opus encoder keeps failing, the payload has to go back to PCM")
                        }
                        continue
                    }
                    encodeFailures = 0

                    try {
                        sock.send(DatagramPacket(packet, HEADER_SIZE + size, target, peerPort))
                        sendFailures = 0
                        lastPacketAt = System.currentTimeMillis()
                    } catch (e: Exception) {
                        if (!running) return
                        sendFailures++
                        if (sendFailures == 1) onEvent("audio: send failed: ${e.message}")
                        if (sendFailures >= SEND_FAILURES_BEFORE_GIVING_UP) {
                            onEvent("audio: $sendFailures sends in a row failed, dropping the client")
                            dropClient("the socket keeps refusing")
                            sendFailures = 0
                            break
                        }
                    }
                    sender.advance(OPUS_FRAMES)
                }
                clockPosition = sender.position
                clockAtUs = System.nanoTime() / 1000L
                continue
            }
            wasCompressed = false

            var offset = 0
            while (offset < totalFrames && running && peer === target) {
                val frames = minOf(framesPerPacket, totalFrames - offset)
                sender.writeHeader(packet, false)

                var w = HEADER_SIZE
                var s = offset * channels
                val end = s + frames * channels
                while (s < end) {
                    val value = pcm[s].toInt()
                    packet[w] = (value and 0xFF).toByte()
                    packet[w + 1] = ((value shr 8) and 0xFF).toByte()
                    w += 2
                    s++
                }

                val length = HEADER_SIZE + frames * bytesPerFrame
                try {
                    sock.send(DatagramPacket(packet, length, target, peerPort))
                    sendFailures = 0
                    lastPacketAt = System.currentTimeMillis()
                } catch (e: Exception) {
                    if (!running) return
                    sendFailures++
                    if (sendFailures == 1) onEvent("audio: send failed: ${e.message}")
                    if (sendFailures >= SEND_FAILURES_BEFORE_GIVING_UP) {
                        onEvent("audio: $sendFailures sends in a row failed, dropping the client")
                        dropClient("the socket keeps refusing")
                        sendFailures = 0
                        break
                    }
                }
                sender.advance(frames)
                offset += frames
            }
            clockPosition = sender.position
            clockAtUs = System.nanoTime() / 1000L
        }
    }

    /**
     * Runs on its own thread so PING and silence keep-alives keep going at their
     * regular cadence even when [pumpLoop] is stuck inside a slow or blocking
     * read (a loopback capture can block for seconds): otherwise the client's
     * 5 s silence timeout fires while capture is just being slow, not dead.
     */
    private fun keepAliveLoop(sock: DatagramSocket) {
        val sender = WfasSender()
        val packet = ByteArray(HEADER_SIZE)
        var lastPing = 0L

        while (running) {
            val target = peer
            if (target == null) {
                Thread.sleep(50)
                lastPing = 0L
                continue
            }

            val now = System.currentTimeMillis()

            if (now - lastPing >= 1000) {
                runCatching { send(sock, target, peerPort, MSG_PING) }
                lastPing = now
            }

            if (now - lastPacketAt >= SILENCE_EVERY_MS) {
                sender.writeHeader(packet, true)
                runCatching { sock.send(DatagramPacket(packet, HEADER_SIZE, target, peerPort)) }
                sender.advanceSilence()
                lastPacketAt = now
            }

            Thread.sleep(SILENCE_EVERY_MS)
        }
    }

    private fun send(sock: DatagramSocket, address: InetAddress, toPort: Int, message: String) {
        val bytes = message.toByteArray(Charsets.US_ASCII)
        sock.send(DatagramPacket(bytes, bytes.size, address, toPort))
    }

    private fun versionOf(message: String): Int? {
        val marker = ";v="
        val at = message.indexOf(marker)
        if (at < 0) return null
        val tail = message.substring(at + marker.length)
        val digits = tail.takeWhile { it.isDigit() }
        return digits.toIntOrNull()
    }
}

