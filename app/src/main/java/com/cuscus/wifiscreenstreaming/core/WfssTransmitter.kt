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
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.max
import kotlin.math.min

/**
 * Where encoded frames go. The platform pipeline calls it from its encoder
 * thread, one whole access unit in Annex-B at a time.
 */
interface WfssFrameSink {

    /** Parameter sets handed over apart from the frames, when the encoder does that. */
    fun parameterSets(sets: ByteArray)

    fun frame(data: ByteArray, offset: Int, length: Int, captureUs: Long, width: Int, height: Int, rotation: Int)

    /** The pipeline died on its own: the session cannot go on. */
    fun failed(reason: String)
}

/**
 * The platform side of the picture: capture and encoder.
 */
interface WfssVideoSource {

    val codec: Int
    val sourceWidth: Int
    val sourceHeight: Int
    val nominalFps: Int

    fun start(sink: WfssFrameSink)

    /**
     * New targets, called often and from the session thread: it must come
     * back at once. A new scale means a new encoder, whose first frame is a
     * keyframe; bitrate and frame rate change with the stream open.
     */
    fun configure(bitrate: Long, fps: Int, scalePercent: Int)

    fun requestKeyframe()

    fun setPaused(paused: Boolean)

    fun stop()
}

/**
 * The platform side of the sound: a WFAS v2 server, untouched on the wire,
 * that can be told what to put in its payload.
 */
interface WfssAudioOutput {

    val port: Int
    val sampleRate: Int
    val channels: Int
    val opusAvailable: Boolean

    /** True when the WFAS client being served sits at this address. */
    fun servingPeer(address: InetAddress): Boolean

    /**
     * The receiver of the session that asked for the sound, the only one
     * allowed to fetch it while the session lasts; null when it is over.
     */
    fun admit(address: InetAddress?)

    /** Counts the WFAS HELLOs seen: each one puts the payload back to PCM. */
    val generation: Int

    /** True once the encoder gave up: the payload has to be agreed back to PCM. */
    val compressionFailed: Boolean

    /** Stops the audio, leaving only WFAS silence frames, and returns the last seq of the encoding that ends here. */
    fun beginSwitch(): Int

    /** Resumes the audio with this payload. */
    fun completeSwitch(encoding: Int, bitrate: Long, payloadChannels: Int)

    fun protectAgainstLoss(on: Boolean)

    /** Media clock and WFAS sample position of the same instant, or null when no audio is flowing. */
    fun clock(): LongArray?
}

/**
 * What the transmitter is doing right now, for the interface.
 */
class WfssLive(
    val peer: String,
    val peerName: String,
    val verified: Boolean,
    val codec: Int,
    val width: Int,
    val height: Int,
    val fps: Int,
    val scale: Int,
    val bitrate: Long,
    val estimate: Long,
    val sentBps: Long,
    val lossPermille: Int,
    val rttMs: Int,
    val queueDelayMs: Int,
    val audioEncoding: Int,
    val audioBitrate: Long,
    val starved: Boolean,
    val paused: Boolean,
    val frames: Long,
    val dropped: Long,
    val retransmitted: Long,
    val keyframes: Long,
    val profile: WfssProfile
)

/**
 * One WFSS v1 session seen from the transmitter. It owns the media socket,
 * paces what the encoder produces, answers retransmission and recovery
 * requests, estimates the bandwidth and turns it into encoder targets.
 *
 * Nothing it handles is ever written anywhere: frames, keys and statistics
 * live in memory and are dropped when the session ends.
 */
class WfssTransmitter(
    private val socket: Socket,
    private val link: WfssLink,
    private val setup: Setup,
    private val listener: Listener
) : WfssFrameSink {

    class Setup(
        val name: String,
        val prefs: WfssPrefs,
        val codecs: Int,
        val preferredCodec: Int,
        val video: ((codec: Int) -> WfssVideoSource?)?,
        val audio: WfssAudioOutput?,
        val inputAllowed: Boolean,
        val opusAllowed: Boolean,
        val maxDatagram: Int = Wfss.DATAGRAM_DEFAULT,
        val startBps: Long = 4_000_000L
    )

    interface Listener {
        fun event(message: String) {}
        fun live(snapshot: WfssLive) {}
        fun input(message: InputMessage) {}
        fun inputActive(active: Boolean) {}
    }

    private class Peer(val address: InetAddress, val port: Int)

    private class Resend(val frame: WfssOutFrame, val index: Int)

    @Volatile
    private var ended = false

    @Volatile
    private var endReason = ""

    private val channel = link.channel
    private val peerAddress: InetAddress = socket.inetAddress
    private val controlOut = LinkedBlockingQueue<ByteArray>()

    private var udp: DatagramSocket? = null
    private var keys: WfssMediaKeys? = null
    private var sealer: WfssSealer? = null
    private var opener: WfssOpener? = null
    private var sessionId = 0
    private var datagram = Wfss.DATAGRAM_DEFAULT
    private var fragSize = Wfss.videoPayload(Wfss.DATAGRAM_DEFAULT)

    @Volatile
    private var peer: Peer? = null
    private val punched = CountDownLatch(1)

    private var peerCaps: WfssCaps? = null
    private var wantVideo = false
    private var wantAudio = false
    private var wantInput = false

    private var source: WfssVideoSource? = null
    private var adapter: WfssAdapter? = null
    private var bwe: WfssBwe? = null
    private val bweLock = Any()
    private val rtt = WfssRtt()

    @Volatile
    private var prefs: WfssPrefs = setup.prefs

    @Volatile
    private var request: WfssPrefsMessage? = null

    @Volatile
    private var prefsDirty = false

    // A monitor with wait/notify: only java.lang.Object has them.
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")
    private val queueLock = java.lang.Object()
    private val queue = ArrayDeque<WfssOutFrame>()
    private val nackInbox = ConcurrentLinkedQueue<LongArray>()
    private val nackWaiting = java.util.concurrent.atomic.AtomicInteger()

    private var codec = Wfss.CODEC_H264

    @Volatile
    private var descriptor: WfssDescriptor? = null
    private var configNumber = 0
    private var cachedSets: ByteArray? = null

    @Volatile
    private var needKey = true

    @Volatile
    private var keyWanted = false

    // A keyframe is many times larger than the frames that follow it, and
    // those frames depend on it: while it is on its way, they may wait longer
    // than MAX_QUEUE_US instead of being thrown away (which would only ask for
    // another large keyframe, and so on: one picture every few seconds).
    // Written and read by the send loop only.
    private var keyGraceUs = 0L
    private var keyGraceUntilUs = 0L
    private var lastKeyRequestUs = 0L
    private var keySpacingUs = KEYFRAME_SPACING_US

    // Number (low 32 bits) of the last keyframe put on the wire, -1 before
    // the first; written by the send loop, read where RECOVER arrives.
    @Volatile
    private var lastKeyNumber = -1L

    // A RECOVER whose last good frame is the last keyframe or newer: that
    // keyframe got through and this is a new loss, answered at the normal
    // pace. Only keyframes that themselves fail make the requests back off.
    @Volatile
    private var freshLoss = false

    // Frames waiting before the send loop gets to them, for longer than the
    // network alone explains: the sender itself cannot keep up (a slow or
    // blocking socket). Ticks in a row, send loop only.
    private var backlogTicks = 0

    // Technical log only: time spent sealing and sending, send loop only.
    private var sealNs = 0L
    private var sendNs = 0L

    private val producedBytes = java.util.concurrent.atomic.AtomicLong()
    private var producedSeen = 0L
    private var producedAtUs = 0L
    private var trim = 1.0

    @Volatile
    private var viewerWantsVideo = true

    @Volatile
    private var watchdogPaused = false
    private var sourcePaused = false

    private var audioActive = false
    private var audioAdmitted = false
    private var policy: WfssAudioPolicy? = null
    private var opusAgreed = false
    private var switchPending: WfssAudioPolicy.Choice? = null
    private var switchAtUs = 0L
    private var switchSeq = 0
    private var audioGeneration = 0
    private var lossProtection = false

    @Volatile
    private var audioAnswer: WfssAudioOk? = null

    private var framesSent = 0L
    private var framesDropped = 0L

    // Technical log only (WfssLog): what came in over the last second, from
    // the encoder and from the receiver. Written by different threads.
    private val logFramesIn = java.util.concurrent.atomic.AtomicLong()
    private val logKeysIn = java.util.concurrent.atomic.AtomicLong()
    private val logRefused = java.util.concurrent.atomic.AtomicLong()
    private val logReports = java.util.concurrent.atomic.AtomicLong()
    private val logNacks = java.util.concurrent.atomic.AtomicLong()
    private val logRecovers = java.util.concurrent.atomic.AtomicLong()

    @Volatile
    private var lastReportInUs = 0L
    private var fragmentsResent = 0L
    private var keyframesSent = 0L
    private var lastDropUs = 0L
    private var inputSeen = false

    private val rateBuckets = LongArray(RATE_BUCKETS)
    private val rateStamp = LongArray(RATE_BUCKETS) { -1L }
    private val mediaBuckets = LongArray(RATE_BUCKETS)

    private fun nowUs(): Long = System.nanoTime() / 1000L

    val isEnded: Boolean get() = ended

    fun stop(reason: String = "stopped") {
        end(reason, Wfss.BYE_NORMAL)
    }

    private fun end(reason: String, code: Int) {
        synchronized(this) {
            if (ended) return
            ended = true
            endReason = reason
        }
        val farewell = Thread { runCatching { channel.send(WfssBye(code, reason).encode()) } }
        farewell.isDaemon = true
        farewell.name = "wfss-t-bye"
        farewell.start()
        runCatching { farewell.join(300) }
        runCatching { udp?.close() }
        runCatching { socket.close() }
        synchronized(queueLock) { queueLock.notifyAll() }
    }

    private fun control(message: WfssControl) {
        if (!ended) controlOut.offer(message.encode())
    }

    private fun <T : WfssControl> expect(wanted: Class<T>): T {
        while (true) {
            val raw = channel.receive()
            val type = raw[0].toInt() and 0xFF
            if (!WfssControl.isControl(type)) continue
            val message = WfssControl.decode(raw) ?: continue
            if (message is WfssBye) throw WssProtocolException("the receiver left: ${message.text.ifBlank { "no reason given" }}")
            if (wanted.isInstance(message)) return wanted.cast(message)
            if (message is WfssPrefsMessage) request = message
        }
    }

    /**
     * Runs the whole session on the calling thread and returns when it is
     * over. The reason it ended is returned for the log.
     */
    fun run(): String {
        try {
            open()
            serve()
        } catch (e: Exception) {
            if (!ended) end("${e.message ?: e.javaClass.simpleName}", Wfss.BYE_ERROR)
        } finally {
            close()
        }
        return endReason
    }

    private fun open() {
        // The read timeout bounds one read, the deadline the whole opening.
        val clock = WfssDeadline(socket)
        clock.arm(OPEN_DEADLINE_MS)
        try {
            negotiate()
        } catch (e: Exception) {
            if (clock.expired) throw WssProtocolException("the receiver took too long to open the session")
            throw e
        } finally {
            clock.finish()
        }
    }

    private fun negotiate() {
        runCatching { socket.soTimeout = OPEN_TIMEOUT_MS }

        val audio = setup.audio
        var features = Wfss.FEATURE_RETRANSMIT or Wfss.FEATURE_MEDIA_CRYPTO
        if (setup.video != null) features = features or Wfss.FEATURE_VIDEO
        if (audio != null) features = features or Wfss.FEATURE_AUDIO
        if (audio != null && setup.opusAllowed && audio.opusAvailable) features = features or Wfss.FEATURE_OPUS
        if (setup.inputAllowed && link.verified) features = features or Wfss.FEATURE_INPUT

        channel.send(
            WfssCaps(
                roles = Wfss.ROLE_TRANSMIT or Wfss.ROLE_RECEIVE,
                codecs = if (setup.video != null) setup.codecs else 0,
                maxWidth = 0,
                maxHeight = 0,
                maxFps = 0,
                features = features,
                maxDatagram = setup.maxDatagram,
                name = setup.name
            ).encode()
        )

        val caps = expect(WfssCaps::class.java)
        peerCaps = caps
        val start = expect(WfssStart::class.java)

        datagram = min(setup.maxDatagram, caps.maxDatagram).coerceIn(Wfss.DATAGRAM_MIN, Wfss.DATAGRAM_MAX)
        fragSize = Wfss.videoPayload(datagram)

        val common = setup.codecs and caps.codecs
        codec = when {
            common and Wfss.codecBit(setup.preferredCodec) != 0 -> setup.preferredCodec
            common and Wfss.codecBit(Wfss.CODEC_H264) != 0 -> Wfss.CODEC_H264
            common and Wfss.codecBit(Wfss.CODEC_H265) != 0 -> Wfss.CODEC_H265
            else -> 0
        }

        wantVideo = start.video && setup.video != null && codec != 0
        wantAudio = start.audio && audio != null
        wantInput = start.input && setup.inputAllowed && link.verified

        if (start.video && setup.video != null && codec == 0) {
            listener.event("no codec in common with the receiver: no picture for this session")
        }
        if (start.input && !wantInput) {
            listener.event(
                if (!link.verified) "the receiver asked to control this device but is not paired: input refused"
                else "the receiver asked to control this device, but remote control is off here"
            )
        }
        if (!wantVideo && !wantAudio && !wantInput) {
            throw WssProtocolException("nothing to serve: no picture, no sound and no control were agreed")
        }

        val local = socket.localAddress
        val media = DatagramSocket(InetSocketAddress(local, 0))
        runCatching { media.sendBufferSize = 1 shl 20 }
        runCatching { media.receiveBufferSize = 1 shl 18 }
        media.soTimeout = 250
        udp = media

        sessionId = (WssCrypto.randomBytes(2).let { ((it[0].toInt() and 0xFF) shl 8) or (it[1].toInt() and 0xFF) })
        val derived = WfssMediaKeys.derive(link.exporter, sessionId, transmitter = true)
        keys = derived
        sealer = WfssSealer(derived.sendKey, derived.sendPrefix, sessionId)
        opener = WfssOpener(derived.receiveKey, derived.receivePrefix, sessionId)

        channel.send(WfssMedia(media.localPort, sessionId, link.verified, datagram).encode())

        thread("wfss-t-udp") { receiveLoop(media) }
        thread("wfss-t-control-out") { controlOutLoop() }

        if (!punched.await(PUNCH_TIMEOUT_MS, TimeUnit.MILLISECONDS)) {
            throw WssProtocolException("the receiver never reached the media port ${media.localPort}/udp: a firewall may be blocking it")
        }
        runCatching { socket.soTimeout = 0 }

        opusAgreed = audio != null && setup.opusAllowed && audio.opusAvailable &&
            caps.has(Wfss.FEATURE_OPUS) && audio.sampleRate == 48000

        listener.event(
            "session open with ${link.peerName.ifBlank { peerAddress.hostAddress }}: " +
                (if (link.verified) "paired and verified" else "NOT verified, watching only") +
                ", datagrams of $datagram bytes, cipher ${WfssAead.engineName()}"
        )
    }

    private fun capped(base: WfssPrefs, width: Int, height: Int, fps: Int): WfssPrefs {
        val caps = peerCaps ?: return base
        var scale = base.scale
        var rate = base.fps

        if (caps.maxWidth > 0 && caps.maxHeight > 0 && width > 0 && height > 0) {
            val fit = min(
                max(caps.maxWidth, caps.maxHeight) * 100L / max(width, height),
                min(caps.maxWidth, caps.maxHeight) * 100L / min(width, height)
            )
            if (fit < 100) {
                val top = WfssQuality.SCALE_LADDER.firstOrNull { it <= fit }?.toLong() ?: max(10L, fit)
                scale = if (scale.auto) {
                    val hi = min(scale.max, top)
                    WfssDim(true, min(scale.fixed, hi), min(scale.min, hi), hi)
                } else {
                    WfssDim.pinned(min(scale.fixed, top))
                }
            }
        }
        if (caps.maxFps in 1 until fps) {
            val top = caps.maxFps.toLong()
            rate = if (rate.auto) {
                val hi = min(rate.max, top)
                WfssDim(true, min(rate.fixed, hi), min(rate.min, hi), hi)
            } else {
                WfssDim.pinned(min(rate.fixed, top))
            }
        }
        return base.copy(scale = scale, fps = rate)
    }

    private fun effectivePrefs(width: Int, height: Int, fps: Int): WfssPrefs {
        var base = setup.prefs
        if (base.bitrate.auto && base.bitrate.max <= 0L) {
            val generous = WfssQuality.generousBitrate(codec, width, height, fps)
            val floor = base.bitrate.min.coerceIn(MIN_VIDEO_BPS, generous)
            base = base.copy(bitrate = WfssDim(true, generous, floor, generous))
        }
        return capped(base, width, height, fps).restrict(request)
    }

    private fun serve() {
        val now = nowUs()
        val audio = setup.audio

        if (wantAudio && audio != null) {
            audioActive = true
            // Only now, and only because this session asked for the sound,
            // may its receiver fetch it.
            audioAdmitted = true
            audio.admit(peerAddress)
            audioGeneration = audio.generation
            policy = WfssAudioPolicy(prefs.audio, opusAgreed, audio.sampleRate, audio.channels)
            control(
                WfssAudio(
                    port = audio.port,
                    sampleRate = audio.sampleRate,
                    channels = audio.channels,
                    encoding = Wfss.AUDIO_PCM,
                    bitrate = 0,
                    lastSeq = 0,
                    payloadChannels = audio.channels
                )
            )
        }

        val audioNominal = if (audioActive) policy?.nominalBps() ?: 0L else 0L

        if (wantVideo) {
            val made = setup.video?.invoke(codec)
                ?: throw WssProtocolException("the capture pipeline did not start")
            source = made
            prefs = effectivePrefs(made.sourceWidth, made.sourceHeight, made.nominalFps)
            val planner = WfssAdapter(made.sourceWidth, made.sourceHeight, made.nominalFps, made.codec, prefs)
            adapter = planner

            val ceiling = prefs.bitrate.high + audioNominal
            val estimator = WfssBwe(min(setup.startBps, ceiling), MIN_TOTAL_BPS, ceiling, now)
            bwe = estimator

            planner.update(max(MIN_VIDEO_BPS, estimator.target - audioNominal), now, settling = true)
            made.configure(planner.bitrate, planner.fps, planner.scale)
            control(prefs.message())
            made.start(this)
        } else {
            prefs = setup.prefs.restrict(request)
            bwe = WfssBwe(min(setup.startBps, MAX_BLIND_BPS), MIN_TOTAL_BPS, MAX_BLIND_BPS, now)
            control(prefs.message())
            listener.event("no picture in this session: " + if (wantInput) "this device only takes commands" else "sound only")
        }

        if (wantInput) listener.inputActive(true)

        thread("wfss-t-control-in") { controlInLoop() }
        sendLoop()
    }

    private fun thread(name: String, body: () -> Unit): Thread = Thread {
        try {
            body()
        } catch (e: Throwable) {
            if (!ended) end("$name: ${e.message ?: e.javaClass.simpleName}", Wfss.BYE_ERROR)
        }
    }.also {
        it.isDaemon = true
        it.name = name
        it.start()
    }

    private fun controlOutLoop() {
        while (!ended) {
            val message = controlOut.poll(250, TimeUnit.MILLISECONDS) ?: continue
            channel.send(message)
        }
    }

    private fun controlInLoop() {
        var lastVideoNoteUs = -NOTE_GAP_US
        while (!ended) {
            val raw = try {
                channel.receive()
            } catch (e: Exception) {
                if (!ended) end("control channel closed: ${e.message}", Wfss.BYE_NORMAL)
                return
            }
            val type = raw[0].toInt() and 0xFF

            if (WfssControl.isControl(type)) {
                when (val message = WfssControl.decode(raw)) {
                    is WfssPrefsMessage -> {
                        request = message
                        prefsDirty = true
                    }
                    is WfssAudioOk -> audioAnswer = message
                    is WfssBye -> {
                        end("the receiver left" + if (message.text.isBlank()) "" else ": ${message.text}", Wfss.BYE_NORMAL)
                        return
                    }
                    else -> Unit
                }
                continue
            }

            val input = InputMessage.decode(raw) ?: continue
            if (input is InputMessage.Video) {
                // A change is always applied; the line in the log is not
                // repeated for a receiver that keeps flipping it.
                val changed = viewerWantsVideo != input.wanted
                viewerWantsVideo = input.wanted
                val now = nowUs()
                if (changed && now - lastVideoNoteUs >= NOTE_GAP_US) {
                    lastVideoNoteUs = now
                    listener.event(
                        if (input.wanted) "the receiver asked for the picture back"
                        else "the receiver only wants to drive: capture paused, nothing is being encoded"
                    )
                }
                continue
            }
            if (input is InputMessage.Ping) continue
            if (!wantInput) continue
            if (!inputSeen) {
                inputSeen = true
                listener.event("input: first message received, channel is alive")
            }
            listener.input(input)
        }
    }

    private fun receiveLoop(media: DatagramSocket) {
        val buffer = ByteArray(2048)
        val plain = ByteArray(2048)
        val packet = DatagramPacket(buffer, buffer.size)
        val open = opener ?: return
        var reportWindowUs = 0L
        var reportsInWindow = 0

        while (!ended) {
            packet.setData(buffer, 0, buffer.size)
            try {
                media.receive(packet)
            } catch (_: SocketTimeoutException) {
                continue
            } catch (e: Exception) {
                if (!ended) end("media socket closed: ${e.message}", Wfss.BYE_ERROR)
                return
            }

            val from = packet.address ?: continue
            if (from != peerAddress) continue

            val n = open.open(buffer, packet.length, plain)
            if (n < 0) continue

            // The first datagram that authenticates fixes where the media
            // goes for the rest of the session. A copy replayed from another
            // port must not be able to move it.
            val known = peer
            if (known == null) {
                peer = Peer(from, packet.port)
                punched.countDown()
            } else if (known.port != packet.port) {
                continue
            }

            when (open.type) {
                Wfss.MEDIA_REPORT -> {
                    val report = WfssReport.read(plain, 0, n) ?: continue
                    val now = nowUs()
                    // Reports come every 50 ms and a network may deliver a
                    // few of them together. Far more than that is not a
                    // receiver measuring, and each one costs time under the
                    // lock: the excess is dropped.
                    if (now - reportWindowUs >= REPORT_WINDOW_US) {
                        reportWindowUs = now
                        reportsInWindow = 0
                    }
                    if (++reportsInWindow > MAX_REPORTS_PER_WINDOW) continue
                    logReports.incrementAndGet()
                    lastReportInUs = now
                    rtt.onReport(report, now and 0xFFFFFFFFL)
                    val extra = if (audioActive) policy?.nominalBps() ?: 0L else 0L
                    val sent = sentBps(now, rateBuckets)
                    synchronized(bweLock) {
                        bwe?.onReport(report, now, rtt.smoothedUs, extra, sent)
                    }
                }

                Wfss.MEDIA_NACK -> {
                    if (n < 2) continue
                    val entries = min(plain[1].toInt() and 0xFF, (n - 2) / Wfss.NACK_ENTRY_SIZE)
                    logNacks.addAndGet(entries.toLong())
                    for (i in 0 until entries) {
                        if (nackWaiting.get() >= MAX_NACK_WAITING) break
                        nackWaiting.incrementAndGet()
                        val at = 2 + i * Wfss.NACK_ENTRY_SIZE
                        nackInbox.offer(
                            longArrayOf(
                                Bytes.u32(plain, at),
                                Bytes.u16(plain, at + 4).toLong(),
                                Bytes.u16(plain, at + 6).toLong()
                            )
                        )
                    }
                    synchronized(queueLock) { queueLock.notifyAll() }
                }

                Wfss.MEDIA_RECOVER -> {
                    logRecovers.incrementAndGet()
                    WfssLog.d("tx") {
                        val reason = if (n >= 2) plain[1].toInt() and 0xFF else -1
                        val why = when (reason) {
                            Wfss.RECOVER_LOST -> "frames were lost"
                            Wfss.RECOVER_DECODER -> "its decoder failed or fell behind"
                            Wfss.RECOVER_START -> "the first keyframe did not come"
                            else -> "reason $reason"
                        }
                        val lastGood = if (n >= Wfss.RECOVER_BODY_SIZE) Bytes.u32(plain, 2) else -1L
                        "RECOVER from the receiver: $why (last good frame $lastGood): a keyframe is wanted"
                    }
                    val key = lastKeyNumber
                    if (n >= Wfss.RECOVER_BODY_SIZE && key >= 0 && Bytes.diff32(Bytes.u32(plain, 2), key) >= 0) freshLoss = true
                    keyWanted = true
                }

                else -> Unit
            }
        }
    }

    private fun account(nowUs: Long, bytes: Int, media: Boolean) {
        val bucket = nowUs / RATE_BUCKET_US
        val slot = (bucket % RATE_BUCKETS).toInt()
        if (rateStamp[slot] != bucket) {
            rateStamp[slot] = bucket
            rateBuckets[slot] = 0
            mediaBuckets[slot] = 0
        }
        rateBuckets[slot] += bytes.toLong()
        if (media) mediaBuckets[slot] += bytes.toLong()
    }

    private fun sentBps(nowUs: Long, buckets: LongArray): Long {
        val bucket = nowUs / RATE_BUCKET_US
        var total = 0L
        for (i in 0 until RATE_BUCKETS) {
            if (rateStamp[i] >= 0 && bucket - rateStamp[i] < RATE_BUCKETS) total += buckets[i]
        }
        return total * 8L * 1_000_000L / (RATE_BUCKETS * RATE_BUCKET_US)
    }

    override fun parameterSets(sets: ByteArray) {
        if (sets.isNotEmpty()) cachedSets = sets.copyOf()
    }

    override fun failed(reason: String) {
        end("capture stopped: $reason", Wfss.BYE_ERROR)
    }

    /**
     * One encoded frame from the pipeline. It is tagged, completed with the
     * descriptor and the parameter sets when it is a keyframe, and queued
     * for the pacer. Nothing here waits on the network.
     */
    override fun frame(data: ByteArray, offset: Int, length: Int, captureUs: Long, width: Int, height: Int, rotation: Int) {
        if (ended || length <= 0) return
        if (!viewerWantsVideo || watchdogPaused) {
            logRefused.incrementAndGet()
            return
        }

        val hevc = codec == Wfss.CODEC_H265
        val scan = AnnexB.scan(data, offset, length, hevc)
        logFramesIn.incrementAndGet()
        if (scan.key) logKeysIn.incrementAndGet()
        if (scan.slices == 0) {
            if (scan.sps || scan.pps || scan.vps) {
                AnnexB.parameterSets(data, offset, length, hevc)?.let { cachedSets = it }
            }
            return
        }

        val shape = WfssDescriptor(codec, rotation, width, height)
        val changed = !shape.same(descriptor)
        if (changed && !scan.key) {
            needKey = true
            keyWanted = true
            return
        }
        if (needKey && !scan.key) {
            framesDropped++
            return
        }

        var sets: ByteArray? = null
        if (scan.key) {
            if (scan.parameterSets(hevc)) {
                cachedSets = AnnexB.parameterSets(data, offset, length, hevc)
            } else {
                sets = cachedSets
                if (sets == null) {
                    needKey = true
                    keyWanted = true
                    return
                }
            }
        }

        if (changed) {
            configNumber = if (descriptor == null) 1 else (configNumber + 1) and 0xFF
            descriptor = shape
            control(
                WfssConfig(
                    number = configNumber,
                    codec = codec,
                    width = width,
                    height = height,
                    rotation = rotation,
                    fps = adapter?.fps ?: 0,
                    parameterSets = cachedSets ?: ByteArray(0)
                )
            )
            listener.event("configuration $configNumber: $shape")
        }

        val payload: ByteArray
        var flags = 0
        if (scan.key) {
            flags = Wfss.FLAG_KEY or Wfss.FLAG_CONFIG
            val extra = sets?.size ?: 0
            payload = ByteArray(Wfss.DESCRIPTOR_SIZE + extra + length)
            shape.write(payload, 0)
            if (sets != null) System.arraycopy(sets, 0, payload, Wfss.DESCRIPTOR_SIZE, extra)
            System.arraycopy(data, offset, payload, Wfss.DESCRIPTOR_SIZE + extra, length)
            needKey = false
        } else {
            if (scan.discardable) flags = Wfss.FLAG_DISCARDABLE
            payload = data.copyOfRange(offset, offset + length)
        }

        producedBytes.addAndGet(payload.size.toLong())
        val out = WfssOutFrame(configNumber, flags, captureUs, payload, fragSize)
        out.queuedAtUs = nowUs()
        synchronized(queueLock) {
            queue.addLast(out)
            queueLock.notifyAll()
        }
    }

    /** Drops every queued frame, overwriting it. Call with queueLock held. */
    private fun clearQueueLocked() {
        for (f in queue) f.wipe()
        queue.clear()
    }

    /**
     * Frames that waited too long are not sent late: they are dropped,
     * discardable ones first. Never while a keyframe is on the wire: what
     * queues behind it waited for the keyframe, not for a slow network, and
     * dropping it would break the chain the keyframe just started, ask for
     * the next keyframe and queue again behind that one.
     */
    private fun shedQueue(nowUs: Long, keyOnWire: Boolean) {
        if (keyOnWire) return
        synchronized(queueLock) {
            val oldest = queue.firstOrNull() ?: return
            val limit = MAX_QUEUE_US + if (nowUs < keyGraceUntilUs) keyGraceUs else 0L
            if (nowUs - oldest.queuedAtUs <= limit) return

            val kept = ArrayDeque<WfssOutFrame>()
            var shed = 0
            for (f in queue) {
                if (f.discardable) {
                    shed++
                    f.wipe()
                } else {
                    kept.addLast(f)
                }
            }
            if (shed > 0) {
                queue.clear()
                queue.addAll(kept)
                framesDropped += shed
            }

            val still = queue.firstOrNull()
            if (still != null && nowUs - still.queuedAtUs > limit) {
                framesDropped += queue.size
                clearQueueLocked()
                needKey = true
                keyWanted = true
            }
            lastDropUs = nowUs
        }
    }

    private fun sendLoop() {
        val media = udp ?: return
        val seal = sealer ?: return
        val body = ByteArray(Wfss.DATAGRAM_MAX)
        val wire = ByteArray(Wfss.DATAGRAM_MAX + 64)
        val packet = DatagramPacket(wire, 0)
        val padding = ByteArray(Wfss.DATAGRAM_MAX)
        val padLength = datagram - Wfss.HEADER_SIZE - Wfss.TAG_SIZE

        val store = ArrayDeque<WfssOutFrame>()
        val byNumber = HashMap<Long, WfssOutFrame>()
        val resend = ArrayDeque<Resend>()

        var current: WfssOutFrame? = null
        var keyStartUs = 0L
        var gapUs = 0L
        var releaseUs = 0L
        var nextNumber = 0L
        var lastTickUs = 0L
        var lastStateUs = 0L
        var lastClockUs = 0L
        var lastConfigure = LongArray(3)
        var lastConfigureUs = 0L
        var probeCredit = 0.0
        var resendCredit = (datagram * RESEND_BURST_DATAGRAMS).toDouble()
        var lastLoopUs = nowUs()
        var silentSinceUs = 0L
        var stateDirty = true
        var lastPrefsUs = -PREFS_GAP_US
        var lastPrefsNoteUs = -NOTE_GAP_US
        // Technical log only: counters at the previous line.
        var logAtUs = nowUs()
        var loggedSent = 0L
        var loggedKeys = 0L
        var loggedDropped = 0L
        var loggedResent = 0L

        fun transmit(type: Int, length: Int, isMedia: Boolean) {
            val to = peer ?: return
            val now = nowUs()
            val t0 = System.nanoTime()
            val n = seal.seal(type, now, body, 0, length, wire)
            val t1 = System.nanoTime()
            packet.setData(wire, 0, n)
            packet.address = to.address
            packet.port = to.port
            try {
                media.send(packet)
            } catch (e: Exception) {
                if (!ended) throw e
            }
            sendNs += System.nanoTime() - t1
            sealNs += t1 - t0
            account(now, n, isMedia)
        }

        try {
            while (!ended) {
                val now = nowUs()
                val elapsed = now - lastLoopUs
                lastLoopUs = now

                if (seal.exhausted) {
                    end("packet numbers about to wrap: the session has to be renegotiated", Wfss.BYE_REKEY)
                    break
                }

                // What is sent again has a budget of its own, a share of the
                // estimate with room for one burst: a receiver that keeps asking
                // cannot turn requests into a flood, and the same fragment is
                // not repeated before the first copy had time to arrive.
                val resendGapUs = (rtt.smoothedUs / 2).coerceIn(MIN_RESEND_GAP_US, MAX_RESEND_GAP_US)
                while (true) {
                    val entry = nackInbox.poll() ?: break
                    nackWaiting.decrementAndGet()
                    val wanted = byNumber[entry[0]] ?: continue
                    val first = entry[1].toInt()
                    val sentSoFar = if (wanted === current) wanted.nextIndex else wanted.count
                    val last = if (entry[2].toInt() == Wfss.NACK_TO_END) sentSoFar else min(sentSoFar, first + entry[2].toInt())
                    var i = first
                    while (i < last && resend.size < MAX_RESEND_QUEUE) {
                        if (wanted.mayResend(i, now, resendGapUs)) resend.addLast(Resend(wanted, i))
                        i++
                    }
                }

                val resendBps = max(MIN_RESEND_BPS, synchronized(bweLock) { bwe?.target ?: 0L } / 2)
                resendCredit = min(
                    (datagram * RESEND_BURST_DATAGRAMS).toDouble(),
                    resendCredit + resendBps / 8.0 * elapsed / 1_000_000.0
                )
                var burst = 0
                while (resend.isNotEmpty() && burst < MAX_RESEND_BURST && resendCredit >= datagram) {
                    val item = resend.removeFirst()
                    val n = item.frame.writeFragment(item.index, true, body, 0)
                    transmit(Wfss.MEDIA_VIDEO, n, true)
                    resendCredit -= datagram
                    fragmentsResent++
                    burst++
                }

                shedQueue(now, current?.key == true)

                if (current == null) {
                    val next = synchronized(queueLock) { queue.removeFirstOrNull() }
                    if (next != null) {
                        next.number = nextNumber++
                        current = next
                        byNumber[next.number] = next
                        store.addLast(next)

                        val fps = max(1, adapter?.fps ?: 30)
                        val spreadUs = 1_000_000L * 8 / 10 / fps
                        val paceBps = max(MIN_PACE_BPS, (synchronized(bweLock) { bwe?.target ?: 0L } * PACE_FACTOR).toLong())
                        val minGapUs = datagram * 8L * 1_000_000L / paceBps
                        // Frames already waiting: no spreading, the backlog goes out at full pace.
                        val backlog = synchronized(queueLock) { queue.isNotEmpty() }
                        gapUs = if (backlog) minGapUs else max(spreadUs / next.count, minGapUs)
                        if (next.key) {
                            // The time this keyframe should take on the wire, twice over, is what
                            // the frames behind it may wait; corrected with the time it really
                            // took once it is out (a slower link than the estimate says).
                            keyGraceUs = min(2L * next.count * gapUs, MAX_KEY_GRACE_US)
                            keyGraceUntilUs = now + keyGraceUs + KEY_GRACE_TAIL_US
                            keyStartUs = now
                        }
                        if (releaseUs < now - MAX_CATCH_UP_US) releaseUs = now
                        framesSent++
                        if (next.key) {
                            keyframesSent++
                            lastKeyNumber = next.number and 0xFFFFFFFFL
                        }
                    }
                }

                val sending = current
                if (sending != null) {
                    var sentNow = 0
                    while (sending.nextIndex < sending.count && releaseUs <= now && sentNow < MAX_BURST) {
                        val n = sending.writeFragment(sending.nextIndex, false, body, 0)
                        transmit(Wfss.MEDIA_VIDEO, n, true)
                        sending.nextIndex++
                        releaseUs += gapUs
                        sentNow++
                    }
                    if (sending.nextIndex >= sending.count) {
                        sending.sentAtUs = now
                        current = null
                        if (sending.key) {
                            // The backlog behind it drains at full pace: it may be as old as the
                            // keyframe took, twice over, before it is given up.
                            val took = now - keyStartUs
                            keyGraceUs = min(max(keyGraceUs, 2L * took), MAX_KEY_GRACE_US)
                            keyGraceUntilUs = now + keyGraceUs + KEY_GRACE_TAIL_US
                            WfssLog.d("tx") { "keyframe out: ${sending.count} pieces in ${took / 1000} ms, frames behind it may wait ${(MAX_QUEUE_US + keyGraceUs) / 1000} ms" }
                        }
                    }
                }

                while (store.isNotEmpty()) {
                    val oldest = store.first()
                    if (oldest === current || oldest.sentAtUs == 0L || now - oldest.sentAtUs < RESEND_MEMORY_US) break
                    store.removeFirst()
                    byNumber.remove(oldest.number)
                    // Nothing may send it again: what was still queued for it goes, and the picture is overwritten.
                    if (resend.isNotEmpty()) resend.removeAll { it.frame === oldest }
                    oldest.wipe()
                }

                val probing = synchronized(bweLock) { bwe?.probing(now) == true }
                if (probing && peer != null) {
                    val goal = synchronized(bweLock) { bwe?.probeRateBps ?: 0L }
                    val already = sentBps(now, mediaBuckets)
                    val extraBps = max(0L, goal - already)
                    probeCredit += extraBps / 8.0 * elapsed / 1_000_000.0
                    var sentPad = 0
                    while (probeCredit >= padLength && sentPad < MAX_BURST) {
                        System.arraycopy(padding, 0, body, 0, padLength)
                        transmit(Wfss.MEDIA_PROBE, padLength, false)
                        probeCredit -= padLength
                        sentPad++
                    }
                    if (probeCredit > padLength * 4) probeCredit = padLength * 4.0
                } else {
                    probeCredit = 0.0
                }

                if (now - lastTickUs >= TICK_US) {
                    lastTickUs = now

                    val planner = adapter
                    val estimator = bwe

                    // Frames that wait in this queue are invisible to the receiver's
                    // reports: their send time is stamped when they finally leave. When
                    // they keep waiting outside a keyframe's grace, what this side
                    // manages to send is the limit, and the estimate comes down to it.
                    val waitedUs = synchronized(queueLock) { queue.firstOrNull()?.let { now - it.queuedAtUs } ?: 0L }
                    val inGrace = current?.key == true || now < keyGraceUntilUs
                    backlogTicks = if (!inGrace && waitedUs > SENDER_BACKLOG_US) backlogTicks + 1 else 0
                    if (backlogTicks >= SENDER_BACKLOG_TICKS && estimator != null) {
                        backlogTicks = 0
                        val managed = sentBps(now, mediaBuckets)
                        val lowered = synchronized(bweLock) { estimator.senderLimited(managed, now) }
                        if (lowered) WfssLog.d("tx") { "this side sends only ${managed / 1000} kbps while frames wait ${waitedUs / 1000} ms: estimate lowered" }
                    }

                    var total = 0L
                    var paused = false
                    var resumed = false
                    var settling = false
                    if (estimator != null) {
                        synchronized(bweLock) {
                            estimator.tick(now)
                            total = estimator.target
                            paused = estimator.paused
                            settling = estimator.state == WfssBwe.State.STARTUP
                            if (estimator.resumed) {
                                estimator.resumed = false
                                resumed = true
                            }
                        }
                    }

                    if (paused != watchdogPaused) {
                        watchdogPaused = paused
                        stateDirty = true
                        listener.event(
                            if (paused) "no report from the receiver for 2 s: picture paused, control and sound stay up"
                            else "reports are back: picture resumed"
                        )
                        if (paused) {
                            silentSinceUs = now
                            synchronized(queueLock) { clearQueueLocked() }
                        }
                    }
                    if (resumed) {
                        needKey = true
                        keyWanted = true
                        silentSinceUs = 0
                    }
                    if (watchdogPaused && silentSinceUs != 0L && now - silentSinceUs > GIVE_UP_US) {
                        end("the receiver went silent", Wfss.BYE_NORMAL)
                        break
                    }

                    val nominal = audioTick(now, total, settling)

                    if (prefsDirty && now - lastPrefsUs < PREFS_GAP_US) {
                        // Asked again too soon: it waits its turn.
                    } else if (prefsDirty && planner != null) {
                        prefsDirty = false
                        lastPrefsUs = now
                        val made = source
                        if (made != null) {
                            prefs = effectivePrefs(made.sourceWidth, made.sourceHeight, made.nominalFps)
                            planner.prefs = prefs
                            synchronized(bweLock) {
                                estimator?.limits(MIN_TOTAL_BPS, prefs.bitrate.high + nominal)
                            }
                            control(prefs.message())
                            stateDirty = true
                            if (now - lastPrefsNoteUs >= NOTE_GAP_US) {
                                lastPrefsNoteUs = now
                                listener.event("preferences updated: profile ${prefs.profile.label}")
                            }
                        }
                    } else if (prefsDirty) {
                        prefsDirty = false
                        lastPrefsUs = now
                        prefs = setup.prefs.restrict(request)
                        control(prefs.message())
                    }

                    val made = source
                    if (planner != null && made != null) {
                        val shouldPause = watchdogPaused || !viewerWantsVideo
                        if (shouldPause != sourcePaused) {
                            sourcePaused = shouldPause
                            made.setPaused(shouldPause)
                            if (!shouldPause) {
                                needKey = true
                                keyWanted = true
                            }
                            stateDirty = true
                        }

                        val budget = max(MIN_VIDEO_BPS, total - nominal)
                        if (planner.update(budget, now, settling)) stateDirty = true

                        if (producedAtUs == 0L) {
                            producedAtUs = now
                            producedSeen = producedBytes.get()
                        } else if (now - producedAtUs >= TRIM_WINDOW_US) {
                            val bytes = producedBytes.get()
                            val madeBps = (bytes - producedSeen) * 8_000_000L / (now - producedAtUs)
                            producedSeen = bytes
                            producedAtUs = now
                            val wanted = planner.bitrate
                            trim = when {
                                sourcePaused -> trim
                                madeBps > wanted * 11 / 10 -> max(MIN_TRIM, trim * wanted / madeBps)
                                else -> min(1.0, trim * 1.05)
                            }
                        }

                        val setpoint = max(MIN_VIDEO_BPS / 2, (planner.bitrate * trim).toLong())
                        val differs = lastConfigure[1] != planner.fps.toLong() ||
                            lastConfigure[2] != planner.scale.toLong() ||
                            Math.abs(lastConfigure[0] - setpoint) * 50 > lastConfigure[0] ||
                            (lastConfigure[0] != setpoint && now - lastConfigureUs > 500_000L)
                        if (differs) {
                            lastConfigure = longArrayOf(setpoint, planner.fps.toLong(), planner.scale.toLong())
                            lastConfigureUs = now
                            made.configure(setpoint, planner.fps, planner.scale)
                        }

                        if (keySpacingUs > KEYFRAME_SPACING_US && now - lastKeyRequestUs > KEYFRAME_CALM_US) {
                            keySpacingUs = KEYFRAME_SPACING_US
                        }
                        if (freshLoss && keyWanted) {
                            // The last keyframe arrived: a new loss is not a storm.
                            keySpacingUs = KEYFRAME_SPACING_US
                        }
                        if (keyWanted && !sourcePaused && now - lastKeyRequestUs >= keySpacingUs) {
                            keyWanted = false
                            if (!freshLoss && lastKeyRequestUs != 0L && now - lastKeyRequestUs < KEYFRAME_STORM_US) {
                                keySpacingUs = min(keySpacingUs * 2, MAX_KEYFRAME_SPACING_US)
                            }
                            freshLoss = false
                            lastKeyRequestUs = now
                            WfssLog.d("tx") { "keyframe asked of the encoder (spacing now ${keySpacingUs / 1000} ms)" }
                            made.requestKeyframe()
                        }
                    }

                    if (stateDirty || now - lastStateUs >= STATE_EVERY_US) {
                        stateDirty = false
                        lastStateUs = now
                        publish(now, total)
                    }

                    if (WfssLog.on && now - logAtUs >= 1_000_000L) {
                        logAtUs = now
                        val queued = synchronized(queueLock) { queue.size }
                        val reportAge = if (lastReportInUs == 0L) -1L else (now - lastReportInUs) / 1000L
                        val line = "from encoder ${logFramesIn.getAndSet(0)} frames (${logKeysIn.getAndSet(0)} key, " +
                            "${logRefused.getAndSet(0)} refused while paused)  " +
                            "sent ${framesSent - loggedSent} frames (${keyframesSent - loggedKeys} key)  " +
                            "dropped ${framesDropped - loggedDropped}  pieces resent ${fragmentsResent - loggedResent}  queue $queued  " +
                            "| from receiver: reports ${logReports.getAndSet(0)} (last ${reportAge} ms ago)  " +
                            "nack entries ${logNacks.getAndSet(0)}  recovers ${logRecovers.getAndSet(0)}  " +
                            "| target ${total / 1000} kbps  paused: watchdog $watchdogPaused, viewer ${!viewerWantsVideo}, source $sourcePaused  " +
                            "key wanted $keyWanted, spacing ${keySpacingUs / 1000} ms  " +
                            "| seal ${sealNs / 1_000_000} ms, socket ${sendNs / 1_000_000} ms in this second"
                        WfssLog.d("tx") { line }
                        loggedSent = framesSent
                        loggedKeys = keyframesSent
                        loggedDropped = framesDropped
                        loggedResent = fragmentsResent
                        sealNs = 0L
                        sendNs = 0L
                    }

                    if (audioActive && now - lastClockUs >= CLOCK_EVERY_US) {
                        lastClockUs = now
                        setup.audio?.clock()?.let { control(WfssClock(it[0], it[1])) }
                    }
                }

                val idle = current == null && resend.isEmpty() && !probing
                if (idle) {
                    synchronized(queueLock) {
                        if (queue.isEmpty() && nackInbox.isEmpty() && !ended) queueLock.wait(IDLE_WAIT_MS)
                    }
                } else {
                    val due = (resend.isNotEmpty() && resendCredit >= datagram) || (current != null && releaseUs <= nowUs())
                    if (!due) Thread.sleep(1)
                }
            }
        } finally {
            // The pictures kept for sending again, and the last fragment in clear, are overwritten.
            current?.wipe()
            for (f in store) f.wipe()
            store.clear()
            byNumber.clear()
            resend.clear()
            body.fill(0)
            wire.fill(0)
        }
    }

    /**
     * Keeps the WFAS payload in step with the bandwidth and returns what
     * the audio costs on the wire. The switch itself follows the rules of
     * the specification: silence, AUDIO with the last seq, AUDIO_OK, resume.
     */
    private fun audioTick(nowUs: Long, totalBps: Long, settling: Boolean): Long {
        val audio = setup.audio ?: return 0L
        val chooser = policy ?: return 0L
        if (!audioActive) return 0L

        if (audio.generation != audioGeneration) {
            audioGeneration = audio.generation
            switchPending = null
            chooser.adopted(WfssAudioPolicy.Choice(Wfss.AUDIO_PCM, 0, audio.channels), nowUs)
        }

        if (audio.compressionFailed && opusAgreed) {
            opusAgreed = false
            listener.event("audio: the Opus encoder failed, going back to PCM")
        }

        val answer = audioAnswer
        val pending = switchPending
        if (pending != null) {
            if (answer != null) {
                audioAnswer = null
                switchPending = null
                if (answer.accepted && answer.encoding == pending.encoding) {
                    audio.completeSwitch(pending.encoding, pending.bitrate, pending.channels)
                    chooser.adopted(pending, nowUs)
                    listener.event(
                        if (pending.encoding == Wfss.AUDIO_OPUS) {
                            "audio: payload now Opus at ${pending.bitrate / 1000} kbps" + if (pending.channels == 1) " mono" else ""
                        } else {
                            "audio: payload back to PCM"
                        }
                    )
                } else {
                    opusAgreed = false
                    fallBackToPcm(audio, chooser, nowUs, "the receiver could not take the compressed payload")
                }
            } else if (nowUs - switchAtUs > SWITCH_TIMEOUT_US) {
                switchPending = null
                opusAgreed = false
                fallBackToPcm(audio, chooser, nowUs, "the receiver did not confirm the new payload")
            }
            return chooser.nominalBps()
        }
        if (answer != null) audioAnswer = null

        val here = audio.servingPeer(peerAddress)
        val wanted = when {
            !opusAgreed || !here -> WfssAudioPolicy.Choice(Wfss.AUDIO_PCM, 0, audio.channels)
            // The estimate starts low on purpose and doubles: no point in
            // compressing for a number that is about to change.
            settling -> chooser.current
            else -> chooser.decide(totalBps, nowUs)
        }

        if (!wanted.same(chooser.current) && (here || chooser.current.encoding != Wfss.AUDIO_PCM)) {
            switchSeq = audio.beginSwitch()
            switchPending = wanted
            switchAtUs = nowUs
            control(
                WfssAudio(
                    port = audio.port,
                    sampleRate = audio.sampleRate,
                    channels = audio.channels,
                    encoding = wanted.encoding,
                    bitrate = wanted.bitrate,
                    lastSeq = switchSeq,
                    payloadChannels = wanted.channels
                )
            )
        }

        val lossy = synchronized(bweLock) { (bwe?.loss ?: 0.0) > 0.02 }
        if (lossy != lossProtection && chooser.current.encoding == Wfss.AUDIO_OPUS) {
            lossProtection = lossy
            audio.protectAgainstLoss(lossy)
        }

        return chooser.nominalBps()
    }

    private fun fallBackToPcm(audio: WfssAudioOutput, chooser: WfssAudioPolicy, nowUs: Long, why: String) {
        val pcm = WfssAudioPolicy.Choice(Wfss.AUDIO_PCM, 0, audio.channels)
        control(
            WfssAudio(
                port = audio.port,
                sampleRate = audio.sampleRate,
                channels = audio.channels,
                encoding = Wfss.AUDIO_PCM,
                bitrate = 0,
                lastSeq = switchSeq,
                payloadChannels = audio.channels
            )
        )
        audio.completeSwitch(Wfss.AUDIO_PCM, 0, audio.channels)
        chooser.adopted(pcm, nowUs)
        listener.event("audio: $why, staying on PCM")
    }

    private fun publish(nowUs: Long, totalBps: Long) {
        val planner = adapter
        val shape = descriptor
        var lossNow = 0.0
        var queueDelay = 0L
        synchronized(bweLock) {
            bwe?.let {
                lossNow = it.loss
                queueDelay = it.queueDelayUs
            }
        }
        val chooser = policy
        val audioEncoding = if (audioActive) chooser?.current?.encoding ?: Wfss.AUDIO_PCM else Wfss.AUDIO_PCM
        val audioBitrate = if (audioActive) chooser?.nominalBps() ?: 0L else 0L
        val starved = (planner?.starved == true) || (lastDropUs != 0L && nowUs - lastDropUs < 2_000_000L)

        var flags = 0
        if (starved) flags = flags or Wfss.STATE_STARVED
        if (watchdogPaused || !viewerWantsVideo) flags = flags or Wfss.STATE_PAUSED

        val state = WfssState(
            bitrate = planner?.bitrate ?: 0L,
            fps = planner?.fps ?: 0,
            scale = planner?.scale ?: 100,
            width = shape?.width ?: 0,
            height = shape?.height ?: 0,
            flags = flags,
            estimate = totalBps,
            audioEncoding = audioEncoding,
            audioBitrate = audioBitrate,
            lossPermille = (lossNow * 1000).toInt().coerceIn(0, 1000),
            rtt = (rtt.smoothedUs / 100L).toInt().coerceIn(1, 0xFFFF)
        )
        control(state)

        listener.live(
            WfssLive(
                peer = peerAddress.hostAddress ?: "",
                peerName = link.peerName,
                verified = link.verified,
                codec = codec,
                width = state.width,
                height = state.height,
                fps = state.fps,
                scale = state.scale,
                bitrate = state.bitrate,
                estimate = totalBps,
                sentBps = sentBps(nowUs, rateBuckets),
                lossPermille = state.lossPermille,
                rttMs = (state.rttUs / 1000L).toInt(),
                queueDelayMs = (queueDelay / 1000L).toInt(),
                audioEncoding = audioEncoding,
                audioBitrate = audioBitrate,
                starved = starved,
                paused = watchdogPaused || !viewerWantsVideo,
                frames = framesSent,
                dropped = framesDropped,
                retransmitted = fragmentsResent,
                keyframes = keyframesSent,
                profile = prefs.profile
            )
        )
    }

    private fun close() {
        if (!ended) end("session over", Wfss.BYE_NORMAL)
        runCatching { source?.stop() }
        source = null

        val audio = setup.audio
        if (audio != null && audioActive) {
            val chooser = policy
            if (switchPending != null || chooser?.current?.encoding == Wfss.AUDIO_OPUS) {
                runCatching { audio.completeSwitch(Wfss.AUDIO_PCM, 0, audio.channels) }
            }
        }
        audioActive = false
        if (audio != null && audioAdmitted) {
            audioAdmitted = false
            runCatching { audio.admit(null) }
        }

        if (wantInput) runCatching { listener.inputActive(false) }

        synchronized(queueLock) { clearQueueLocked() }
        nackInbox.clear()
        nackWaiting.set(0)
        controlOut.clear()
        cachedSets = null
        keys?.wipe()
        keys = null
        sealer?.wipe()
        sealer = null
        opener?.wipe()
        opener = null
        link.wipe()
        runCatching { udp?.close() }
        runCatching { socket.close() }
    }

    companion object {
        private const val OPEN_TIMEOUT_MS = 15_000
        private const val OPEN_DEADLINE_MS = 30_000L
        private const val REPORT_WINDOW_US = 100_000L
        private const val MAX_REPORTS_PER_WINDOW = 8
        private const val MAX_NACK_WAITING = 1024
        private const val MIN_RESEND_BPS = 500_000L
        private const val RESEND_BURST_DATAGRAMS = 64
        private const val MIN_RESEND_GAP_US = 5_000L
        private const val MAX_RESEND_GAP_US = 100_000L
        private const val NOTE_GAP_US = 2_000_000L
        private const val PREFS_GAP_US = 500_000L
        private const val PUNCH_TIMEOUT_MS = 10_000L
        private const val TICK_US = 50_000L
        private const val STATE_EVERY_US = 1_000_000L
        private const val CLOCK_EVERY_US = 1_000_000L
        private const val KEYFRAME_SPACING_US = 500_000L
        private const val MAX_KEYFRAME_SPACING_US = 2_000_000L
        private const val KEYFRAME_STORM_US = 1_500_000L
        private const val KEYFRAME_CALM_US = 5_000_000L
        private const val TRIM_WINDOW_US = 1_000_000L
        private const val MIN_TRIM = 0.5
        private const val RESEND_MEMORY_US = 500_000L
        private const val MAX_QUEUE_US = 100_000L
        private const val SENDER_BACKLOG_US = 50_000L
        private const val SENDER_BACKLOG_TICKS = 3
        /** At most this much more wait behind a keyframe, and only within the tail after it. */
        // Below the receiver's bound on lateness (1.5 s), so what waited is still shown.
        private const val MAX_KEY_GRACE_US = 1_200_000L
        private const val KEY_GRACE_TAIL_US = 500_000L
        private const val MAX_CATCH_UP_US = 5_000L
        private const val SWITCH_TIMEOUT_US = 3_000_000L
        private const val GIVE_UP_US = 15_000_000L
        private const val IDLE_WAIT_MS = 5L
        private const val MAX_BURST = 32
        private const val MAX_RESEND_BURST = 16
        private const val MAX_RESEND_QUEUE = 2048
        private const val PACE_FACTOR = 2.5
        private const val MIN_PACE_BPS = 2_000_000L
        private const val MIN_TOTAL_BPS = 150_000L
        private const val MIN_VIDEO_BPS = 100_000L
        private const val MAX_BLIND_BPS = 4_000_000L
        private const val RATE_BUCKETS = 20
        private const val RATE_BUCKET_US = 10_000L
    }
}

