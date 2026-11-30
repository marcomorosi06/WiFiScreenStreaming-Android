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
import java.util.concurrent.atomic.AtomicBoolean

private const val PROTOCOL_VERSION = 2
private const val MAGIC_0 = 0x57.toByte()
private const val MAGIC_1 = 0x46.toByte()
private const val HEADER_SIZE = 10
private const val MTU = 1400

private const val MSG_HELLO = "HELLO_FROM_CLIENT"
private const val MSG_HELLO_ACK = "HELLO_ACK"
private const val MSG_INCOMPATIBLE = "WFAS_INCOMPATIBLE"
private const val MSG_AUTH_REQUIRED = "WFAS_AUTH_REQUIRED"
private const val MSG_UNAUTHORIZED = "WFAS_UNAUTHORIZED"
private const val MSG_BUSY = "WFAS_BUSY"
private const val MSG_PING = "PING"
private const val MSG_BYE = "BYE"
private const val MSG_CLIENT_BYE = "CLIENT_BYE"

private const val SILENCE_TIMEOUT_MS = 5000L
private const val HANDSHAKE_MS = 15000L
private const val HELLO_EVERY_MS = 500L

/** Longest Opus packet: 120 ms at 48 kHz. */
private const val MAX_OPUS_FRAMES = 5760

/** Where the client puts what it hears: the sound card of the platform. */
interface WfasAudioSink {

    /** Opens the output for interleaved 16 bit samples. */
    fun open(sampleRate: Int, channels: Int): Boolean

    /** Writes count interleaved samples. Drops them rather than block when too much is already waiting. */
    fun write(samples: ShortArray, count: Int)

    /** Frames written and not heard yet. */
    fun pendingFrames(): Int

    fun close()
}

/**
 * Decodes the payload when two WiFi Screen Streaming applications agreed on
 * Opus on their own control channel. WFAS itself knows nothing about it.
 */
interface WfasPayloadDecoder {

    fun open(sampleRate: Int, channels: Int): Boolean

    /** Decodes one packet into interleaved samples. Returns the frames written, 0 on failure. */
    fun decode(packet: ByteArray, offset: Int, length: Int, out: ShortArray): Int

    fun close()
}

/**
 * WFAS v2 unicast client, without a key. HELLO, timings, control messages
 * and header are exactly those of WFAS v2.
 *
 * The address is a numeric address of the local network, never a name.
 * What it hears goes to the sink and nowhere else.
 */
class WfasClient(
    private val address: InetAddress,
    private val port: Int,
    private val sampleRate: Int,
    private val channels: Int,
    private val sink: WfasAudioSink,
    private val decoderFactory: (() -> WfasPayloadDecoder?)?,
    private val onStatus: (String) -> Unit
) {

    private val running = AtomicBoolean(false)
    private var socket: DatagramSocket? = null
    private var thread: Thread? = null

    private val payloadLock = Any()

    // The payload in use, and the one announced to start after a given seq.
    private var opus = false
    private var nextOpus = false
    private var nextChannels = 1
    private var switchAfter = -1
    private var decoder: WfasPayloadDecoder? = null
    private var decoderChannels = 0

    @Volatile
    private var heardPosition = -1L

    @Volatile
    private var heardFrames = 0

    val isRunning: Boolean get() = running.get()

    fun start() {
        if (!Lan.isLocal(address)) {
            onStatus("audio: ${address.hostAddress} is not an address of the local network")
            return
        }
        if (running.getAndSet(true)) return
        thread = Thread { run() }.also {
            it.isDaemon = true
            it.name = "wfas-client"
            it.start()
        }
    }

    fun stop() {
        if (!running.getAndSet(false)) return
        val sock = socket
        if (sock != null) runCatching { send(sock, MSG_CLIENT_BYE) }
        runCatching { sock?.close() }
        runCatching { thread?.join(300) }
    }

    /**
     * The payload after the packet numbered lastSeq is Opus (or PCM again).
     * What comes up to that seq is dropped. False when it cannot be played.
     */
    fun prepare(opusPayload: Boolean, payloadChannels: Int, lastSeq: Int): Boolean {
        if (opusPayload && (decoderFactory == null || sampleRate != 48000)) return false
        synchronized(payloadLock) {
            nextOpus = opusPayload
            nextChannels = payloadChannels.coerceIn(1, 2)
            switchAfter = lastSeq and 0xFFFF
        }
        return true
    }

    /** WFAS sample position being heard right now, or -1 when unknown. */
    fun playing(): Long {
        val at = heardPosition
        if (at < 0) return -1L
        val pending = runCatching { sink.pendingFrames() }.getOrDefault(0)
        return (at + heardFrames - pending) and 0xFFFFFFFFL
    }

    private fun run() {
        var opened = false
        try {
            val sock = DatagramSocket()
            sock.soTimeout = 1000
            socket = sock

            if (!handshake(sock)) return

            if (!sink.open(sampleRate, channels)) {
                onStatus("audio: the sound output did not open")
                return
            }
            opened = true
            onStatus("audio connected")

            val buffer = ByteArray(MTU)
            val packet = DatagramPacket(buffer, buffer.size)
            val pcm = ShortArray(MTU)
            val decoded = ShortArray(MAX_OPUS_FRAMES * 2)
            val widened = ShortArray(MAX_OPUS_FRAMES * maxOf(2, channels))
            var lastHeard = System.currentTimeMillis()

            while (running.get()) {
                packet.setData(buffer, 0, buffer.size)
                try {
                    sock.receive(packet)
                } catch (_: SocketTimeoutException) {
                    if (System.currentTimeMillis() - lastHeard > SILENCE_TIMEOUT_MS) {
                        onStatus("audio: timeout")
                        break
                    }
                    continue
                }
                // Only the server this client talks to; nothing from anywhere else.
                if (packet.address != address || packet.port != port) continue

                lastHeard = System.currentTimeMillis()
                val length = packet.length

                if (isAudio(buffer, length)) {
                    val silence = buffer[3].toInt() and 1 != 0
                    val payload = length - HEADER_SIZE
                    if (silence || payload <= 0) continue
                    val seq = ((buffer[4].toInt() and 0xFF) shl 8) or (buffer[5].toInt() and 0xFF)
                    val position = Bytes.u32(buffer, 6)
                    play(buffer, payload, seq, position, pcm, decoded, widened)
                    continue
                }

                val text = String(buffer, 0, length, Charsets.US_ASCII)
                when {
                    text == MSG_PING -> Unit
                    text.startsWith(MSG_BYE) -> {
                        onStatus("audio: the server closed")
                        running.set(false)
                    }
                }
            }

            runCatching { send(sock, MSG_CLIENT_BYE) }
        } catch (e: Exception) {
            if (running.get()) onStatus("audio: ${e.javaClass.simpleName}: ${e.message}")
        } finally {
            running.set(false)
            if (opened) runCatching { sink.close() }
            synchronized(payloadLock) {
                runCatching { decoder?.close() }
                decoder = null
            }
            heardPosition = -1
            synchronized(payloadLock) {
                opus = false
                switchAfter = -1
            }
            runCatching { socket?.close() }
        }
    }

    private fun play(
        buffer: ByteArray,
        payload: Int,
        seq: Int,
        position: Long,
        pcm: ShortArray,
        decoded: ShortArray,
        widened: ShortArray
    ) {
        var useOpus: Boolean
        var payloadChannels: Int
        synchronized(payloadLock) {
            val after = switchAfter
            if (after >= 0) {
                val distance = (seq - after) and 0xFFFF
                // Up to the announced seq the old payload is still flowing: dropped, never mistaken for the new one.
                if (distance == 0 || distance > 0x8000) return
                opus = nextOpus
                switchAfter = -1
                if (opus && (decoder == null || decoderChannels != nextChannels)) {
                    runCatching { decoder?.close() }
                    val made = decoderFactory?.invoke()
                    decoder = if (made != null && made.open(48000, nextChannels)) made else null
                    decoderChannels = nextChannels
                    if (decoder == null) onStatus("audio: the Opus decoder did not open")
                }
            }
            useOpus = opus
            payloadChannels = decoderChannels
        }

        if (!useOpus) {
            val count = minOf(payload / 2, pcm.size)
            var r = HEADER_SIZE
            for (i in 0 until count) {
                pcm[i] = ((buffer[r].toInt() and 0xFF) or (buffer[r + 1].toInt() shl 8)).toShort()
                r += 2
            }
            val frames = count / maxOf(1, channels)
            sink.write(pcm, frames * channels)
            heardPosition = position
            heardFrames = frames
            return
        }

        val active = synchronized(payloadLock) { decoder } ?: return
        val frames = runCatching { active.decode(buffer, HEADER_SIZE, payload, decoded) }.getOrDefault(0)
        if (frames <= 0 || frames > MAX_OPUS_FRAMES) return
        if (payloadChannels == channels) {
            sink.write(decoded, frames * channels)
        } else if (payloadChannels == 1) {
            // Mono payload on a stereo session: the same sample on every channel.
            for (i in 0 until frames) for (c in 0 until channels) widened[i * channels + c] = decoded[i]
            sink.write(widened, frames * channels)
        } else {
            for (i in 0 until frames) widened[i] = decoded[i * payloadChannels]
            sink.write(widened, frames)
        }
        heardPosition = position
        heardFrames = frames
    }

    private fun handshake(sock: DatagramSocket): Boolean {
        val hello = "$MSG_HELLO;v=$PROTOCOL_VERSION"
        val buffer = ByteArray(MTU)
        val packet = DatagramPacket(buffer, buffer.size)
        val deadline = System.currentTimeMillis() + HANDSHAKE_MS
        var nextHello = 0L

        while (running.get() && System.currentTimeMillis() < deadline) {
            val now = System.currentTimeMillis()
            if (now >= nextHello) {
                send(sock, hello)
                nextHello = now + HELLO_EVERY_MS
            }

            packet.setData(buffer, 0, buffer.size)
            try {
                sock.receive(packet)
            } catch (_: SocketTimeoutException) {
                continue
            }
            if (packet.address != address || packet.port != port) continue

            if (isAudio(buffer, packet.length)) continue

            val text = String(buffer, 0, packet.length, Charsets.US_ASCII)
            when {
                text.startsWith(MSG_HELLO_ACK) -> return true
                text.startsWith(MSG_AUTH_REQUIRED) -> {
                    onStatus("audio: the server wants a key, not supported here")
                    return false
                }
                text.startsWith(MSG_UNAUTHORIZED) -> {
                    onStatus("audio: unauthorized")
                    return false
                }
                text.startsWith(MSG_BUSY) -> {
                    onStatus("audio: server busy with another client")
                    return false
                }
                text.startsWith(MSG_INCOMPATIBLE) -> {
                    onStatus("audio: incompatible protocol version")
                    return false
                }
            }
        }
        if (running.get()) onStatus("audio: no reply from the WFAS server")
        return false
    }

    private fun send(sock: DatagramSocket, message: String) {
        val bytes = message.toByteArray(Charsets.US_ASCII)
        sock.send(DatagramPacket(bytes, bytes.size, address, port))
    }

    private fun isAudio(buffer: ByteArray, length: Int): Boolean =
        length >= HEADER_SIZE &&
            buffer[0] == MAGIC_0 &&
            buffer[1] == MAGIC_1 &&
            buffer[2].toInt() == PROTOCOL_VERSION
}
