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
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.max
import kotlin.math.min

/**
 * The platform side of the picture on the receiver: the decoder and what it
 * draws on. Called from one thread, in decoding order.
 */
interface WfssVideoSink {

    /** Opens the decoder, or reconfigures it, for the keyframe that follows. */
    fun configure(shape: WfssDescriptor, parameterSets: ByteArray?)

    /**
     * One access unit in Annex-B. False when the decoder cannot go on from
     * here. The data is the caller's again once this returns: a sink that
     * needs it later copies it.
     *
     * show is false when a newer frame is already due: this one must still
     * be decoded, because the next ones refer to it, but converting and
     * drawing it would only delay them. A sink whose drawing costs nothing
     * (a hardware decoder rendering to a surface) may ignore it.
     */
    fun frame(data: ByteArray, offset: Int, length: Int, captureUs: Long, key: Boolean, damaged: Boolean, show: Boolean): Boolean

    fun stop()
}

/**
 * The platform side of the sound on the receiver: a WFAS v2 client,
 * untouched on the wire, that can be told what its payload holds.
 */
interface WfssAudioInput {

    /** Starts the WFAS client. Every WFAS session starts with a PCM payload. */
    fun start(address: InetAddress, port: Int, sampleRate: Int, channels: Int)

    /**
     * Gets ready for a payload that begins after the packet numbered
     * lastSeq: what comes before is dropped, the decoder is prepared.
     * False when this side cannot play it.
     */
    fun prepare(encoding: Int, bitrate: Long, payloadChannels: Int, lastSeq: Int): Boolean

    /** WFAS sample position being heard right now, or -1 when unknown. */
    fun playing(): Long

    fun stop()
}

/**
 * What the receiver is doing right now, for the interface.
 */
class WfssView(
    val verified: Boolean,
    val peerName: String,
    val shape: WfssDescriptor?,
    val shownFps: Double,
    val receivedBps: Long,
    val frames: Long,
    val lostFrames: Long,
    val skippedFrames: Long,
    val repairedFragments: Long,
    val nacks: Long,
    val recovers: Long,
    val frozen: Boolean,
    val latencyMs: Int,
    val state: WfssState?,
    val profile: WfssProfile,
    /** How long the frames waited for the decoder, on average: above a few tens of ms this device decodes too slowly. */
    val decoderBehindMs: Int = 0
)

/**
 * One WFSS v1 session seen from the receiver. It keeps the media socket,
 * measures what arrives, puts the frames back together, asks for what is
 * missing while it can still be shown, and hands whole frames to the
 * decoder in order.
 *
 * Nothing it handles is ever written anywhere.
 */
class WfssReceiver(
    private val socket: Socket,
    private val link: WfssLink,
    private val setup: Setup,
    private val listener: Listener
) {

    class Setup(
        val name: String,
        val wantVideo: Boolean,
        val wantAudio: Boolean,
        val wantInput: Boolean,
        val codecs: Int,
        val maxWidth: Int,
        val maxHeight: Int,
        val maxFps: Int,
        val opusAllowed: Boolean,
        val request: WfssPrefsMessage?,
        val video: WfssVideoSink?,
        val audio: WfssAudioInput?,
        val maxDatagram: Int = Wfss.DATAGRAM_DEFAULT,
        val mediaPort: ((Int) -> Int)? = null
    )

    interface Listener {
        fun event(message: String) {}

        /** The session is up. inputGranted says whether mouse and keyboard may be sent. */
        fun opened(caps: WfssCaps, verified: Boolean, video: Boolean, audio: Boolean, inputGranted: Boolean) {}

        fun shape(shape: WfssDescriptor) {}
        fun state(state: WfssState) {}
        fun prefs(prefs: WfssPrefs) {}
        fun view(snapshot: WfssView) {}

        /** The transmitter closed because its keys are worn out: connect again. */
        fun renegotiate() {}
    }

    private class Ready(
        val data: ByteArray,
        val length: Int,
        val capture: Long,
        val key: Boolean,
        val descriptor: Boolean,
        val damaged: Boolean,
        val releaseUs: Long,
        val arrivedUs: Long
    ) {
        /** The picture is overwritten once the decoder had it, or when it is dropped. */
        fun wipe() = data.fill(0)
    }

    /** Empties the decoder queue, overwriting every frame in it. */
    private fun dropReady() {
        while (true) {
            val item = ready.poll() ?: break
            item.wipe()
        }
        readyBytes.set(0)
    }

    @Volatile
    private var ended = false

    @Volatile
    private var endReason = ""

    val channel: SecureChannel get() = link.channel

    @Volatile
    var inputGranted = false
        private set

    private val peerAddress: InetAddress = socket.inetAddress

    private var udp: DatagramSocket? = null
    private var keys: WfssMediaKeys? = null
    private var sealer: WfssSealer? = null
    private var opener: WfssOpener? = null
    private var datagram = Wfss.DATAGRAM_DEFAULT

    private var peerCaps: WfssCaps? = null
    private var videoExpected = false

    @Volatile
    private var profile = WfssProfile.DEFAULT

    @Volatile
    private var rttUs = 20_000L

    @Volatile
    private var latestState: WfssState? = null

    @Volatile
    private var decoderBroken = false

    @Volatile
    private var lastControlUs = 0L

    @Volatile
    private var shape: WfssDescriptor? = null

    private val ready = LinkedBlockingQueue<Ready>()
    private val readyBytes = java.util.concurrent.atomic.AtomicLong()

    @Volatile
    private var intervalUs = 16_667L

    @Volatile
    private var avExtraUs = 0L

    @Volatile
    private var clockCapture = -1L

    @Volatile
    private var clockSample = 0L

    @Volatile
    private var audioRate = 48000

    @Volatile
    private var lastShownCapture = -1L

    @Volatile
    private var shownFrames = 0L

    @Volatile
    private var latencyUs = 0L

    /** Average time from a whole frame to the decoder taking it, beyond its planned playout. */
    @Volatile
    private var behindUs = 0L

    private var audioStarted = false
    private var audioRefused = false
    private var decoder: Thread? = null

    private fun nowUs(): Long = System.nanoTime() / 1000L

    val isEnded: Boolean get() = ended

    fun stop(reason: String = "stopped") {
        end(reason, true)
    }

    private fun end(reason: String, sayBye: Boolean) {
        synchronized(this) {
            if (ended) return
            ended = true
            endReason = reason
        }
        if (sayBye) {
            val farewell = Thread { runCatching { channel.send(WfssBye(Wfss.BYE_NORMAL, reason).encode()) } }
            farewell.isDaemon = true
            farewell.name = "wfss-r-bye"
            farewell.start()
            runCatching { farewell.join(300) }
        }
        runCatching { udp?.close() }
        runCatching { socket.close() }
    }

    /** Sends one input message to the transmitter, when this session is allowed to. */
    fun send(message: InputMessage) {
        if (ended) return
        if (message !is InputMessage.Video && !inputGranted) return
        runCatching { channel.send(message.encode()) }
    }

    /** Asks the transmitter for different preferences. It answers with what it really applies. */
    fun ask(request: WfssPrefsMessage) {
        if (ended) return
        runCatching { channel.send(request.encode()) }
    }

    private fun <T : WfssControl> expect(wanted: Class<T>): T {
        while (true) {
            val raw = channel.receive()
            val type = raw[0].toInt() and 0xFF
            if (!WfssControl.isControl(type)) continue
            val message = WfssControl.decode(raw) ?: continue
            if (message is WfssBye) {
                throw WssProtocolException("the transmitter closed: ${message.text.ifBlank { "no reason given" }}")
            }
            if (wanted.isInstance(message)) return wanted.cast(message)
        }
    }

    /**
     * Runs the whole session on the calling thread and returns the reason
     * it ended.
     */
    fun run(): String {
        try {
            open()
            receiveLoop()
        } catch (e: Exception) {
            if (!ended) end(e.message ?: e.javaClass.simpleName, true)
        } finally {
            close()
        }
        return endReason
    }

    private fun open() {
        // An unpaired viewer may be waiting for a person on the other side
        // to allow it: that takes longer than a machine answering.
        runCatching { socket.soTimeout = if (link.verified) OPEN_TIMEOUT_MS else UNVERIFIED_OPEN_TIMEOUT_MS }

        val caps = expect(WfssCaps::class.java)
        peerCaps = caps

        var features = Wfss.FEATURE_RETRANSMIT or Wfss.FEATURE_MEDIA_CRYPTO
        if (setup.opusAllowed && setup.audio != null) features = features or Wfss.FEATURE_OPUS
        if (setup.wantInput) features = features or Wfss.FEATURE_INPUT

        channel.send(
            WfssCaps(
                roles = Wfss.ROLE_TRANSMIT or Wfss.ROLE_RECEIVE,
                codecs = setup.codecs,
                maxWidth = setup.maxWidth,
                maxHeight = setup.maxHeight,
                maxFps = setup.maxFps,
                features = features,
                maxDatagram = setup.maxDatagram,
                name = setup.name
            ).encode()
        )

        val video = setup.wantVideo && setup.video != null && caps.has(Wfss.FEATURE_VIDEO) && (caps.codecs and setup.codecs) != 0
        val audio = setup.wantAudio && setup.audio != null && caps.has(Wfss.FEATURE_AUDIO)
        val input = setup.wantInput && link.verified && caps.has(Wfss.FEATURE_INPUT)
        videoExpected = video

        var streams = 0
        if (video) streams = streams or Wfss.STREAM_VIDEO
        if (audio) streams = streams or Wfss.STREAM_AUDIO
        if (input) streams = streams or Wfss.STREAM_INPUT
        if (streams == 0) {
            throw WssProtocolException(
                when {
                    setup.wantVideo && !caps.has(Wfss.FEATURE_VIDEO) && setup.wantInput && !link.verified ->
                        "the transmitter sends no picture and control needs pairing first"
                    setup.wantVideo && caps.has(Wfss.FEATURE_VIDEO) && (caps.codecs and setup.codecs) == 0 ->
                        "no video codec in common with the transmitter"
                    else -> "the transmitter offers nothing this device asked for"
                }
            )
        }
        channel.send(WfssStart(streams).encode())

        setup.request?.let { channel.send(it.encode()) }

        val media = expect(WfssMedia::class.java)
        datagram = media.datagram.coerceIn(Wfss.DATAGRAM_MIN, Wfss.DATAGRAM_MAX)

        val derived = WfssMediaKeys.derive(link.exporter, media.sessionId, transmitter = false)
        keys = derived
        sealer = WfssSealer(derived.sendKey, derived.sendPrefix, media.sessionId)
        opener = WfssOpener(derived.receiveKey, derived.receivePrefix, media.sessionId)

        val port = setup.mediaPort?.invoke(media.port) ?: media.port
        val out = DatagramSocket(InetSocketAddress(socket.localAddress, 0))
        runCatching { out.receiveBufferSize = 1 shl 21 }
        runCatching { out.sendBufferSize = 1 shl 17 }
        out.connect(InetSocketAddress(peerAddress, port))
        out.soTimeout = RECEIVE_TIMEOUT_MS
        udp = out

        runCatching { socket.soTimeout = 0 }
        inputGranted = input
        lastControlUs = nowUs()

        listener.opened(caps, link.verified, video, audio, input)
        listener.event(
            "session open with ${link.peerName.ifBlank { peerAddress.hostAddress }}: " +
                (if (link.verified) "paired and verified" else "NOT verified: encrypted, but nobody proved who is on the other side")
        )
        if (setup.wantInput && !input) {
            listener.event(
                if (!link.verified) "remote control needs pairing: watching only"
                else "the transmitter does not accept remote control: watching only"
            )
        }

        thread("wfss-r-control") { controlLoop() }
        if (video) decoder = thread("wfss-r-decode") { decodeLoop() }
    }

    private fun thread(name: String, body: () -> Unit): Thread = Thread {
        try {
            body()
        } catch (e: Throwable) {
            if (!ended) end("$name: ${e.message ?: e.javaClass.simpleName}", true)
        }
    }.also {
        it.isDaemon = true
        it.name = name
        it.start()
    }

    private fun controlLoop() {
        while (!ended) {
            val raw = try {
                channel.receive()
            } catch (e: Exception) {
                if (!ended) end("control channel closed: ${e.message}", false)
                return
            }
            lastControlUs = nowUs()
            val type = raw[0].toInt() and 0xFF
            if (!WfssControl.isControl(type)) continue

            when (val message = WfssControl.decode(raw)) {
                is WfssConfig -> listener.event(
                    "configuration ${message.number}: ${Wfss.codecName(message.codec)} " +
                        "${message.width}x${message.height}" + if (message.fps > 0) " at ${message.fps} fps" else ""
                )

                is WfssState -> {
                    latestState = message
                    if (message.rtt > 0) rttUs = message.rttUs
                    listener.state(message)
                }

                is WfssPrefsMessage -> {
                    val fallback = WfssPrefs(
                        profile,
                        WfssDim.pinned(100),
                        WfssDim.pinned(60),
                        WfssDim.pinned(0),
                        WfssAudioPref(WfssAudioPref.AUTO, 0)
                    )
                    val effective = WfssPrefs.from(message, fallback)
                    profile = effective.profile
                    listener.prefs(effective)
                }

                is WfssAudio -> onAudio(message)

                is WfssClock -> {
                    clockSample = message.samplePosition
                    clockCapture = message.captureTime
                }

                is WfssBye -> {
                    if (message.reason == Wfss.BYE_REKEY) listener.renegotiate()
                    end("the transmitter closed" + if (message.text.isBlank()) "" else ": ${message.text}", false)
                    return
                }

                else -> Unit
            }
        }
    }

    private fun onAudio(message: WfssAudio) {
        val audio = setup.audio ?: return
        // What a transmitter announces decides how much memory the player
        // takes: anything outside what a sound card does is refused.
        val sane = message.port in 1..65535 &&
            message.sampleRate in MIN_AUDIO_RATE..MAX_AUDIO_RATE &&
            message.channels in 1..MAX_AUDIO_CHANNELS &&
            message.payloadChannels in 1..MAX_AUDIO_CHANNELS
        if (!sane) {
            if (!audioRefused) {
                audioRefused = true
                listener.event(
                    "audio: the transmitter announced a format this device does not take " +
                        "(${message.sampleRate} Hz, ${message.channels} channels, port ${message.port}): no sound"
                )
            }
            runCatching { channel.send(WfssAudioOk(message.encoding, false).encode()) }
            return
        }
        audioRate = message.sampleRate
        if (!audioStarted) {
            audioStarted = true
            audio.start(peerAddress, message.port, message.sampleRate, message.channels)
        }
        val compressed = message.encoding != Wfss.AUDIO_PCM
        val ok = if (compressed && !setup.opusAllowed) {
            false
        } else {
            runCatching {
                audio.prepare(message.encoding, message.bitrate, message.payloadChannels, message.lastSeq)
            }.getOrDefault(false)
        }
        runCatching { channel.send(WfssAudioOk(message.encoding, ok).encode()) }
    }

    /**
     * The profiles that freeze on a loss (reading, smooth) wait long enough
     * for one NACK and its answer: on a Wi-Fi network whose round trip is
     * close to a frame interval, a budget of two intervals left no time to
     * ask, and every lost piece became a keyframe. Frame rate keeps its short
     * budget: it shows what arrived instead of waiting.
     */
    private fun repairBudget(which: WfssProfile, base: Long, roundTrip: Long): Long =
        if (which == WfssProfile.FRAMERATE) base
        else max(base, (2L * roundTrip + REPAIR_ROOM_US).coerceAtMost(MAX_REPAIR_BUDGET_US))

    private fun budgetFor(which: WfssProfile, interval: Long): Long = when (which) {
        WfssProfile.READING -> (interval * 3).coerceIn(50_000L, 150_000L)
        WfssProfile.FRAMERATE -> interval.coerceIn(16_000L, 50_000L)
        WfssProfile.SMOOTH -> (interval * 2).coerceIn(33_000L, 120_000L)
    }

    private fun receiveLoop() {
        val media = udp ?: return
        val open = opener ?: return
        val seal = sealer ?: return

        val buffer = ByteArray(2048)
        val plain = ByteArray(2048)
        val body = ByteArray(Wfss.DATAGRAM_MAX)
        val wire = ByteArray(Wfss.DATAGRAM_MAX + 64)
        val incoming = DatagramPacket(buffer, buffer.size)
        val outgoing = DatagramPacket(wire, 0)

        val arrivals = WfssArrivals()

        var capture64 = 0L
        var lastCapture32 = -1L
        val transitMin = LongArray(TRANSIT_SECONDS) { Long.MAX_VALUE }
        val transitId = LongArray(TRANSIT_SECONDS) { -1L }
        var lastDeliveredCapture = -1L

        fun transmit(type: Int, length: Int) {
            val n = seal.seal(type, nowUs(), body, 0, length, wire)
            outgoing.setData(wire, 0, n)
            runCatching { media.send(outgoing) }
        }

        val assembler = WfssReassembler(
            Wfss.videoPayload(datagram),
            object : WfssReassembler.Output {

                override fun onFrame(frame: WfssInFrame, damaged: Boolean) {
                    val data = frame.data ?: return
                    val now = frame.completeUs

                    capture64 += if (lastCapture32 < 0) frame.capture else Bytes.diff32(frame.capture, lastCapture32)
                    lastCapture32 = frame.capture

                    if (lastDeliveredCapture >= 0) {
                        val delta = capture64 - lastDeliveredCapture
                        if (delta in 2_000L..500_000L) intervalUs = (intervalUs * 7 + delta) / 8
                    }
                    lastDeliveredCapture = capture64

                    val transit = now - capture64
                    val second = now / 1_000_000L
                    val slot = (second % TRANSIT_SECONDS).toInt()
                    if (transitId[slot] != second) {
                        transitId[slot] = second
                        transitMin[slot] = transit
                    } else if (transit < transitMin[slot]) {
                        transitMin[slot] = transit
                    }
                    var base = Long.MAX_VALUE
                    for (i in 0 until TRANSIT_SECONDS) {
                        if (transitId[i] >= 0 && second - transitId[i] < TRANSIT_SECONDS && transitMin[i] < base) base = transitMin[i]
                    }

                    val release = if (profile == WfssProfile.SMOOTH && base != Long.MAX_VALUE) {
                        capture64 + base + min(MAX_PLAYOUT_US, intervalUs * 2 + avExtraUs)
                    } else {
                        0L
                    }
                    latencyUs = if (base == Long.MAX_VALUE) 0L else max(0L, transit - base)

                    // The decoder is not keeping up: what waits for it is
                    // bounded in frames and in bytes, then dropped.
                    if (ready.size > MAX_READY || readyBytes.get() > MAX_READY_BYTES) {
                        dropReady()
                        data.fill(0)
                        decoderBroken = true
                        return
                    }
                    readyBytes.addAndGet(frame.length.toLong())
                    ready.offer(
                        Ready(data, frame.length, frame.capture, frame.key, frame.hasDescriptor, damaged, release, now)
                    )
                }

                override fun onNack(config: Int, frames: LongArray, firsts: IntArray, counts: IntArray, entries: Int) {
                    // One NACK holds only what fits in the agreed datagram and in the body
                    // buffer; the rest goes in the NACKs that follow, in the same order.
                    val perNack = minOf(Wfss.nackEntries(datagram), (body.size - 2) / Wfss.NACK_ENTRY_SIZE)
                    if (perNack <= 0) return
                    var sent = 0
                    while (sent < entries) {
                        val now = minOf(perNack, entries - sent)
                        body[0] = config.toByte()
                        body[1] = now.toByte()
                        var at = 2
                        for (i in sent until sent + now) {
                            Bytes.put32(body, at, frames[i])
                            Bytes.put16(body, at + 4, firsts[i])
                            Bytes.put16(body, at + 6, counts[i])
                            at += Wfss.NACK_ENTRY_SIZE
                        }
                        transmit(Wfss.MEDIA_NACK, at)
                        sent += now
                    }
                }

                override fun onRecover(config: Int, reason: Int, lastGood: Long) {
                    body[0] = config.toByte()
                    body[1] = reason.toByte()
                    Bytes.put32(body, 2, lastGood)
                    transmit(Wfss.MEDIA_RECOVER, Wfss.RECOVER_BODY_SIZE)
                }
            }
        )

        val startedUs = nowUs()
        var lastReportUs = startedUs
        var lastPunchUs = 0L
        var lastTickUs = 0L
        var lastViewUs = startedUs
        var lastMediaUs = startedUs
        var gotMedia = false
        var windowBytes = 0L
        var windowFrames = shownFrames
        var appliedProfile: WfssProfile? = null
        var appliedInterval = 0L
        var appliedBudget = 50_000L
        // Technical log only: the counters at the previous line, to print what changed.
        val logged = LongArray(6)

        try {
            while (!ended) {
                incoming.setData(buffer, 0, buffer.size)
                var received = false
                try {
                    media.receive(incoming)
                    received = true
                } catch (_: SocketTimeoutException) {
                } catch (e: Exception) {
                    if (!ended) end("media socket closed: ${e.message}", true)
                    return
                }

                val now = nowUs()

                if (received) {
                    val n = open.open(buffer, incoming.length, plain)
                    if (n >= 0) {
                        gotMedia = true
                        lastMediaUs = now
                        windowBytes += incoming.length
                        arrivals.onPacket(open.number, open.sendTime, incoming.length, now)
                        if (open.type == Wfss.MEDIA_VIDEO && videoExpected) assembler.onVideo(plain, n, now)
                    }
                }

                if (now - lastTickUs < TICK_US && received) continue
                lastTickUs = now

                val which = profile
                val interval = intervalUs
                if (which != appliedProfile || Math.abs(interval - appliedInterval) > 1_000L) {
                    appliedProfile = which
                    appliedInterval = interval
                    appliedBudget = budgetFor(which, interval)
                    assembler.freezeOnLoss = which != WfssProfile.FRAMERATE
                }
                val roundTrip = rttUs
                assembler.rttUs = roundTrip
                assembler.waitBudgetUs = repairBudget(which, appliedBudget, roundTrip)
                assembler.frameIntervalUs = interval
                assembler.keyBudgetUs = (roundTrip * 3 + 50_000L).coerceAtMost(MAX_KEY_WAIT_US)

                if (decoderBroken) {
                    decoderBroken = false
                    assembler.decoderFailed(now)
                }
                if (videoExpected) assembler.tick(now)

                if (!gotMedia && now - lastPunchUs >= PUNCH_EVERY_US && now - startedUs < PUNCH_FOR_US) {
                    lastPunchUs = now
                    transmit(Wfss.MEDIA_PUNCH, 0)
                }

                if (now - lastReportUs >= REPORT_EVERY_US) {
                    lastReportUs = now
                    val report = arrivals.report(now, assembler.lastComplete)
                    transmit(Wfss.MEDIA_REPORT, report.write(body, 0))
                }

                if (now - lastViewUs >= VIEW_EVERY_US) {
                    val seconds = (now - lastViewUs) / 1_000_000.0
                    val shown = shownFrames
                    listener.view(
                        WfssView(
                            verified = link.verified,
                            peerName = link.peerName,
                            shape = shape,
                            shownFps = (shown - windowFrames) / seconds,
                            receivedBps = (windowBytes * 8 / seconds).toLong(),
                            frames = assembler.delivered,
                            lostFrames = assembler.lostFrames,
                            skippedFrames = assembler.skippedFrames,
                            repairedFragments = assembler.repairedFragments,
                            nacks = assembler.nacksSent,
                            recovers = assembler.recoversSent,
                            frozen = assembler.frozen,
                            latencyMs = (latencyUs / 1000L).toInt(),
                            state = latestState,
                            profile = which,
                            decoderBehindMs = (behindUs / 1000L).toInt()
                        )
                    )
                    if (WfssLog.on) {
                        val counts = longArrayOf(
                            assembler.delivered, assembler.lostFrames, assembler.skippedFrames,
                            assembler.repairedFragments, assembler.nacksSent, assembler.recoversSent
                        )
                        val d = LongArray(6) { counts[it] - logged[it] }
                        counts.copyInto(logged)
                        val st = latestState
                        val bytes = windowBytes
                        val line = "received %.2f Mbps  frames whole %d  lost %d  skipped %d  pieces repaired %d  nacks %d  recovers %d  "
                            .format(bytes * 8 / seconds / 1e6, d[0], d[1], d[2], d[3], d[4], d[5]) +
                            "frozen ${assembler.frozen}  jitter ${latencyUs / 1000} ms  media silent ${(now - lastMediaUs) / 1000} ms" +
                            (
                                if (st != null) {
                                    "  | transmitter says: ${st.width}x${st.height} ${st.fps} fps  ${st.bitrate / 1000} kbps  estimate ${st.estimate / 1000} kbps  " +
                                        "rtt ${st.rttUs / 1000} ms  loss ${st.lossPermille / 10.0}%  paused ${st.paused}  starved ${st.starved}"
                                } else {
                                    ""
                                }
                                )
                        WfssLog.d("rx-net") { line }
                    }
                    lastViewUs = now
                    windowBytes = 0
                    windowFrames = shown
                    updateSync()
                }

                if (now - lastControlUs > SILENCE_US && now - lastMediaUs > SILENCE_US) {
                    end("the transmitter went silent", true)
                    return
                }
            }
        } finally {
            // Pieces of pictures were in these buffers and in the frames still held.
            buffer.fill(0)
            plain.fill(0)
            wire.fill(0)
            assembler.wipeAll()
        }
    }

    /**
     * Sound usually reaches the ear later than the picture reaches the
     * screen. With the CLOCK pairs the gap can be measured, and in the
     * Smooth profile the picture waits for it.
     */
    private fun updateSync() {
        val audio = setup.audio
        val anchor = clockCapture
        val shown = lastShownCapture
        if (audio == null || anchor < 0 || shown < 0 || profile != WfssProfile.SMOOTH) {
            avExtraUs = 0
            return
        }
        val position = audio.playing()
        if (position < 0) {
            avExtraUs = 0
            return
        }
        val heard = anchor + Bytes.diff32(position, clockSample) * 1_000_000L / max(1, audioRate)
        val lag = Bytes.diff32(shown and 0xFFFFFFFFL, heard and 0xFFFFFFFFL) + avExtraUs
        val wanted = lag.coerceIn(0L, MAX_SYNC_US)
        avExtraUs = (avExtraUs * 3 + wanted) / 4
    }

    private fun decodeLoop() {
        val sink = setup.video ?: return
        var current: WfssDescriptor? = null
        var currentSets: ByteArray? = null
        var healthy = true
        var lastShowUs = 0L
        var lastLateNoteUs = 0L

        // Technical log only (WfssLog): what the decoder did over the last second.
        val decodeTime = WfssMeter()
        var logAtUs = nowUs()
        var taken = 0
        var drawn = 0
        var hidden = 0
        var failed = 0
        var waitingKey = 0
        var lateDropped = 0
        var configured = 0

        while (!ended) {
            if (WfssLog.on) {
                val nowLog = nowUs()
                if (nowLog - logAtUs >= 1_000_000L) {
                    logAtUs = nowLog
                    val line = "taken $taken  drawn $drawn  decoded-not-drawn $hidden  failed $failed  " +
                        "skipped-waiting-key $waitingKey  late-dropped $lateDropped  configured $configured  " +
                        "queue ${ready.size}  behind ${behindUs / 1000} ms  sink.frame ${decodeTime.take()}"
                    WfssLog.d("rx-decode") { line }
                    taken = 0; drawn = 0; hidden = 0; failed = 0; waitingKey = 0; lateDropped = 0; configured = 0
                }
            }
            val item = ready.poll(100, TimeUnit.MILLISECONDS) ?: continue
            taken++
            // Whatever happens to it, the picture is overwritten once the decoder had it.
            try {
                if (readyBytes.addAndGet(-item.length.toLong()) < 0) readyBytes.set(0)

                if (item.releaseUs > 0 && ready.size < CATCH_UP_FRAMES) {
                    val wait = item.releaseUs - nowUs()
                    if (wait > 500) Thread.sleep(min(wait, MAX_PLAYOUT_US) / 1000L, ((min(wait, MAX_PLAYOUT_US) % 1000L) * 1000L).toInt())
                }
                if (ended) break

                // How late this frame reaches the decoder, past the playout it was planned for.
                val takenUs = nowUs()
                val planned = if (item.releaseUs > 0) max(item.releaseUs, item.arrivedUs) else item.arrivedUs
                val lateUs = max(0L, takenUs - planned)
                behindUs = (behindUs * 7 + lateUs) / 8

                // A picture shown seconds late is worse than none: past a bound
                // in time, what waits is dropped and a clean frame is asked for.
                if (lateUs > MAX_BEHIND_US && !item.key) {
                    lateDropped += 1 + ready.size
                    WfssLog.d("rx-decode") { "frame ${lateUs / 1000} ms late: dropping it and ${ready.size} waiting, asking for a keyframe" }
                    dropReady()
                    healthy = false
                    decoderBroken = true
                    behindUs = 0
                    if (takenUs - lastLateNoteUs > LATE_NOTE_US) {
                        lastLateNoteUs = takenUs
                        listener.event("this device decodes more slowly than the frames arrive: late frames dropped, waiting for a clean one")
                    }
                    continue
                }

                var offset = 0
                if (item.descriptor) {
                    val found = WfssDescriptor.read(item.data, 0, item.length)
                    if (found == null) {
                        WfssLog.d("rx-decode") { "keyframe with an unreadable descriptor (${item.length} bytes)" }
                        decoderBroken = true
                        continue
                    }
                    if (found.width > MAX_PICTURE_SIDE || found.height > MAX_PICTURE_SIDE ||
                        found.width.toLong() * found.height.toLong() > MAX_PICTURE_PIXELS
                    ) {
                        // A picture nobody has, announced to make the decoder take memory.
                        end("the transmitter announced a picture of ${found.width}x${found.height}: refused", true)
                        return
                    }
                    offset = Wfss.DESCRIPTOR_SIZE
                    val sets = AnnexB.parameterSets(item.data, offset, item.length - offset, found.hevc)
                    val changed = !found.same(current) ||
                        (sets != null && (currentSets == null || !sets.contentEquals(currentSets)))
                    if (changed || !healthy) {
                        configured++
                        WfssLog.d("rx-decode") {
                            "configure $found  parameter sets ${sets?.size ?: 0} bytes  " +
                                (if (changed) "because the stream changed" else "to recover after a failure")
                        }
                        try {
                            sink.configure(found, sets)
                        } catch (e: Exception) {
                            WfssLog.d("rx-decode") { "configure failed: ${e.javaClass.simpleName}: ${e.message}" }
                            listener.event("decoder: cannot open for $found: ${e.message}")
                            decoderBroken = true
                            healthy = false
                            continue
                        }
                        if (!found.same(current)) {
                            listener.shape(found)
                            listener.event("picture: $found")
                        }
                        current = found
                        currentSets = sets
                        shape = found
                        healthy = true
                    }
                }

                if (current == null || !healthy) {
                    waitingKey++
                    continue
                }

                // Drawn only when no newer frame is due already, and at least now and then.
                val next = ready.peek()
                val show = next == null || (next.releaseUs > 0 && next.releaseUs > takenUs) ||
                    takenUs - lastShowUs >= FORCE_SHOW_US
                val startNs = System.nanoTime()
                val ok = try {
                    sink.frame(item.data, offset, item.length - offset, item.capture, item.key, item.damaged, show)
                } catch (e: Exception) {
                    WfssLog.d("rx-decode") { "sink.frame threw ${e.javaClass.simpleName}: ${e.message}" }
                    listener.event("decoder: ${e.javaClass.simpleName}: ${e.message}")
                    false
                }
                decodeTime.add(System.nanoTime() - startNs)
                if (!ok) {
                    failed++
                    WfssLog.d("rx-decode") {
                        "the decoder refused a frame (key ${item.key}, damaged ${item.damaged}, ${item.length - offset} bytes): " +
                            "waiting for a keyframe"
                    }
                    healthy = false
                    decoderBroken = true
                    continue
                }
                if (show) {
                    drawn++
                    lastShowUs = takenUs
                    lastShownCapture = item.capture
                    shownFrames++
                } else {
                    hidden++
                }
            } finally {
                item.wipe()
            }
        }
        // Parameter sets describe the picture, not its content; still, nothing is kept.
        currentSets?.fill(0)
    }

    private fun close() {
        if (!ended) end("session over", true)
        dropReady()
        // The decoder is only taken apart once the thread feeding it is out
        // of it: a frame still being decoded must not lose its buffers.
        val feeding = decoder
        decoder = null
        if (feeding != null && feeding !== Thread.currentThread()) {
            runCatching { feeding.join(DECODER_JOIN_MS) }
        }
        runCatching { setup.video?.stop() }
        runCatching { setup.audio?.stop() }
        keys?.wipe()
        keys = null
        sealer?.wipe()
        sealer = null
        opener?.wipe()
        opener = null
        link.wipe()
        inputGranted = false
        runCatching { udp?.close() }
        runCatching { socket.close() }
    }

    companion object {
        private const val OPEN_TIMEOUT_MS = 15_000
        private const val UNVERIFIED_OPEN_TIMEOUT_MS = 75_000
        private const val RECEIVE_TIMEOUT_MS = 2
        private const val TICK_US = 1_000L
        private const val REPORT_EVERY_US = 50_000L
        private const val PUNCH_EVERY_US = 100_000L
        private const val PUNCH_FOR_US = 12_000_000L
        private const val VIEW_EVERY_US = 1_000_000L
        private const val SILENCE_US = 8_000_000L
        private const val MAX_KEY_WAIT_US = 1_500_000L
        private const val MAX_PLAYOUT_US = 250_000L
        private const val MAX_SYNC_US = 150_000L
        private const val MAX_READY = 180

        /**
         * Past this, what waits for the decoder is dropped and a keyframe asked
         * for. Below it a late frame is still decoded, only not drawn, and the
         * receiver catches up by itself: asking for a keyframe freezes the
         * picture until it comes, which for a short hiccup (a phone decoder
         * holds five frames, a pause of the runtime) is far worse.
         */
        private const val MAX_BEHIND_US = 1_500_000L
        // One NACK: the 5 ms a piece needs to count as lost, plus a margin.
        private const val REPAIR_ROOM_US = 15_000L
        private const val MAX_REPAIR_BUDGET_US = 200_000L

        /** Even when the decoder is behind, a picture is drawn at least this often. */
        private const val FORCE_SHOW_US = 100_000L

        private const val LATE_NOTE_US = 5_000_000L
        private const val MAX_READY_BYTES = 64L * 1024 * 1024
        private const val CATCH_UP_FRAMES = 6
        private const val DECODER_JOIN_MS = 1_500L
        private const val MIN_AUDIO_RATE = 8_000
        private const val MAX_AUDIO_RATE = 192_000
        private const val MAX_AUDIO_CHANNELS = 8
        private const val MAX_PICTURE_SIDE = 8192
        private const val MAX_PICTURE_PIXELS = 36_000_000L
        private const val TRANSIT_SECONDS = 10
    }
}

