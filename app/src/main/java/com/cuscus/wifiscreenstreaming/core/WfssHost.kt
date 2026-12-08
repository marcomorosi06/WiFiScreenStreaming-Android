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

import java.io.ByteArrayOutputStream
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress

/*
 * Module: core/host
 *
 * The protocol of this program is WFSS and WFSS-control on WFAS v3, from
 * the bundle in wfss/ (specification and reference implementation, used
 * unmodified). It runs in native code (native/wfss-host, a Rust library
 * that drives the bundle with sockets, clocks and the archive): this file
 * is its only door. Commands go in as bytes, events come out as bytes,
 * both in the format of native/wfss-host/src/api.rs, which this file
 * mirrors field for field.
 *
 * Nothing of the protocol is decided here: pairing, keys, chains,
 * handshakes, records, media, the grant of control and every check are in
 * the native code. This side gives it the network interfaces, the
 * pictures and the sound, the answers of the person, and shows what it
 * says.
 */

/** The JNI functions of native/wfss-host (src/jni.rs). */
object WfssNative {
    @JvmStatic external fun nativeStart(dir: ByteArray, key: ByteArray, name: ByteArray, home: ByteArray): Int
    @JvmStatic external fun nativeStop()
    @JvmStatic external fun nativeCommand(command: ByteArray): Boolean
    @JvmStatic external fun nativeVideo(config: Int, flags: Int, captureUs: Long, data: ByteArray): Boolean
    @JvmStatic external fun nativeAudio(epoch: Int, position: Long, captureUs: Long, data: ByteArray): Boolean
    @JvmStatic external fun nativePoll(timeoutMs: Long): ByteArray?
    @JvmStatic external fun nativeNowUs(): Long
}

/** Why the native host did not start (jni.rs, Handle::spawn). */
object WfssStart {
    const val OK = 0
    const val SELFTEST = 1
    const val LOCKED = 2
    const val REMOTE_FS = 3
    const val UNREADABLE = 4
    const val DISK = 5
    const val LIBRARY = 6
    const val RUNNING = 7

    fun describe(code: Int): String = when (code) {
        OK -> "started"
        SELFTEST -> "the self-test of the cryptographic library failed: WFSS does not run on this system"
        LOCKED -> "another copy of this program is running"
        REMOTE_FS -> "the folder of the archive is on a network or FUSE filesystem: the archive is refused there"
        UNREADABLE -> "the archive cannot be read with the key of this system: it was not opened, and nothing was erased"
        DISK -> "the folder of the archive cannot be used"
        LIBRARY -> "the protocol library could not start"
        RUNNING -> "already running"
        else -> "unknown error $code"
    }
}

/** A pair of WFAS v3 as the host reports it. */
data class WfssPair(
    val id: Int,
    val guest: Boolean,
    val suspect: Boolean,
    /** 0 never, 1 ask every time, 2 always. */
    val screen: Int,
    /** 0 never, 1 ask every time, 2 without confirmation (section 28.1). */
    val control: Int,
    /** The longest a grant lasts (section 32.1): 0 30 minutes, 1 one hour, 2 four hours, 3 eight hours, 4 no limit. */
    val limit: Int,
    /** Without confirmation also while this device is in use (section 28.1). */
    val whileUsed: Boolean,
    /** The pair code, the same on both devices ("3F9A-07C2"). */
    val code: String,
    val name: String,
    val blockedAsWatcher: Boolean,
    val blockedAsSharer: Boolean
)

/** A PIN-mode pairing beacon: public, unauthenticated, shown cleaned. */
data class WfssBeacon(
    val ip: ByteArray,
    val port: Int,
    val used: Int,
    val nonce: ByteArray,
    val rawName: ByteArray,
    val name: String
) {
    val address: String get() = runCatching { InetAddress.getByAddress(ip).hostAddress }.getOrDefault("?")
}

/** A viewer of this device. */
data class WfssViewer(
    val id: Long,
    val pair: Int,
    val guest: Boolean,
    val admitted: Boolean,
    val controlling: Boolean,
    /** Its grant of control had no confirmation (section 28.1). */
    val unattended: Boolean,
    val audio: Boolean,
    val name: String,
    val address: String
)

/** An input to inject, decided by the control side of the host. */
sealed class WfssInject {
    data class Pointer(val stream: Int, val x: Int, val y: Int) : WfssInject()
    data class Button(val evdev: Int, val down: Boolean) : WfssInject()
    data class Scroll(val vertical: Int, val horizontal: Int) : WfssInject()
    data class Key(val evdev: Int, val down: Boolean) : WfssInject()
    data class Text(val text: String) : WfssInject()
}

/** What the host says. */
sealed class WfssEvent {
    object Ready : WfssEvent()
    data class Pairs(val pairs: List<WfssPair>) : WfssEvent()
    /** A pairing window opened: kind 1 code (text and QR), 3 PIN. */
    data class Window(val kind: Int, val text: String, val qr: String) : WfssEvent()
    data class WindowClosed(val failedAttempts: Int) : WfssEvent()
    data class Beacon(val beacon: WfssBeacon) : WfssEvent()
    data class PairCode(val code: Int) : WfssEvent()
    data class Paired(val pair: Int, val guest: Boolean, val name: String) : WfssEvent()
    data class PairFailed(val status: Int, val race: Boolean) : WfssEvent()
    data class Question(
        val id: Long,
        val kind: Int,
        val pair: Int,
        val audio: Boolean,
        val watchingPeer: Boolean,
        val name: String,
        val code: String,
        val address: String
    ) : WfssEvent()
    data class QuestionHide(val id: Long) : WfssEvent()
    data class Watch(val pair: Int, val state: Int, val a: Int, val b: Int, val value: Long) : WfssEvent()
    data class VideoConfig(val pair: Int, val configuration: Int, val codec: Int, val width: Int, val height: Int, val rotation: Int, val fps: Int) :
        WfssEvent()
    class VideoFrame(val pair: Int, val flags: Int, val config: Int, val captureUs: Long, val data: ByteArray) : WfssEvent() {
        val key: Boolean get() = flags and 1 != 0
    }
    data class AudioParams(val pair: Int, val epoch: Int, val channels: Int, val frameMs: Int, val bitrate: Int) : WfssEvent()
    class AudioFrame(val pair: Int, val epoch: Int, val position: Long, val captureUs: Long, val opus: ByteArray) : WfssEvent()
    data class Control(val pair: Int, val state: Int, val epoch: Int, val code: Int?, val asking: Boolean, val controlling: Boolean) : WfssEvent()
    data class Viewers(val viewers: List<WfssViewer>) : WfssEvent()
    data class Encoder(val on: Boolean, val configuration: Int, val codec: Int, val width: Int, val height: Int, val fps: Int, val bitrate: Long, val level: Int) :
        WfssEvent()
    data class Encode(val keyframe: Boolean, val still: Boolean, val extra: Boolean) : WfssEvent()
    data class AudioEncoder(val on: Boolean, val epoch: Int, val channels: Int, val frameMs: Int, val bitrate: Int) : WfssEvent()
    data class Inject(val viewer: Long, val input: WfssInject) : WfssEvent()
    data class Portal(val viewer: Long, val op: Int, val state: Int) : WfssEvent()
    data class Alarm(val pair: Int, val asWatcher: Boolean) : WfssEvent()
    data class Notice(val code: Int, val value: Int, val text: String) : WfssEvent()
    /** The switch of control without confirmation (section 6.7, bit 5): in force, and as it will be written. */
    data class Switch(val inForce: Boolean, val toWrite: Boolean) : WfssEvent()
    data class Bitrate(val bps: Long) : WfssEvent()
    data class State(
        val pair: Int,
        val videoBitrate: Long,
        val fps: Int,
        val scale: Int,
        val flags: Int,
        val width: Int,
        val height: Int,
        val bandwidth: Long,
        val audioBitrate: Long,
        val lossPermille: Int,
        val rtt100us: Int
    ) : WfssEvent()
    data class Sharing(val on: Boolean, val listeners: Int) : WfssEvent()
    data class Pause(val pair: Int, val forMs: Long) : WfssEvent()
    data class Fatal(val text: String) : WfssEvent()
    data class ForgetAsked(val pair: Int) : WfssEvent()
    /** The host stopped. */
    object Gone : WfssEvent()
}

/** Constants of the events, as api.rs has them. */
object Wfss {
    // Watch states.
    const val WATCH_LOOKING = 1
    const val WATCH_RETRYING = 2
    const val WATCH_ENDED = 3
    const val WATCH_WAITING = 4
    const val WATCH_OPEN = 5
    const val WATCH_CLOSED = 6
    const val WATCH_FIREWALL = 8
    const val WATCH_THROUGH_ANOTHER = 9
    const val WATCH_REFUSED = 10

    // Question kinds.
    const val Q_SCREEN = 1
    const val Q_GUEST = 2
    const val Q_PAIRING = 3
    const val Q_CONTROL = 4

    // Notices.
    const val N_DISK = 1
    const val N_PAIR_REFUSED = 2
    const val N_NO_PORT = 3
    const val N_SYNC_FOLDER = 4
    const val N_PROPOSE_LOWER = 5
    const val N_WRONG_CODE = 6
    const val N_UNUSABLE = 7
    const val N_UNATTENDED_LOWERED = 12

    // Portal operations.
    const val PORTAL_OPEN = 1
    const val PORTAL_CLOSE = 2
    const val PORTAL_GRANTED = 3
    const val PORTAL_ENDED = 4
    const val PORTAL_LOWERED = 5

    // Pairing windows.
    const val WINDOW_CODE = 1
    const val WINDOW_PIN = 3

    // Codecs of CONFIG.
    const val CODEC_H264 = 1
    const val CODEC_H265 = 2

    fun codecBit(codec: Int): Int = 1 shl (codec - 1)

    fun codecName(codec: Int): String = if (codec == CODEC_H265) "H.265" else "H.264"

    // Input kinds.
    const val INPUT_ABS = 1
    const val INPUT_REL = 2
    const val INPUT_BUTTON = 3
    const val INPUT_SCROLL = 4
    const val INPUT_KEY = 5
    const val INPUT_RELEASE_ALL = 6

    /** Why a gesture of R ended (r.rs, end_code). */
    fun endText(a: Int, b: Int): String = when (a) {
        0 -> "session"
        1 -> when (b) {
            1 -> "the other device is busy (too many viewers, or someone controls it)"
            2 -> "the other device does not allow this device to watch now"
            3 -> "nothing in common: the other device cannot send what was asked"
            else -> "answered $b"
        }
        2 -> "ALARM: the keys of this pair were used elsewhere, or an archive went back in time"
        3 -> "this pair is blocked: pair the devices again"
        4 -> "this pair can no longer be used: pair the devices again"
        5 -> "refused by the other device"
        6 -> "the disk of this device does not write"
        7 -> "not found within two minutes: is the other device sharing, on this network?"
        8 -> "stopped"
        9 -> "the request was not valid"
        else -> "ended ($a)"
    }

    /** How a session ended (r.rs, session_end_code). */
    fun closeText(a: Int, b: Int): String {
        val reason = when (b) {
            0 -> "normal"
            1 -> "rekey failed"
            2 -> "busy"
            3 -> "permission withdrawn or refused"
            4 -> "protocol error"
            5 -> "silence"
            6 -> "suspect keys"
            7 -> "removed by the sharing device"
            8 -> "pair removed or replaced"
            else -> "reason $b"
        }
        return when (a) {
            1 -> "closed here ($reason)"
            2 -> "closed by the other device ($reason)"
            3 -> "closed ($reason)"
            4 -> "closed: a record did not authenticate"
            5 -> "the connection was closed"
            6 -> "no answer from the watching device"
            7 -> "closed: a counter or the random source failed"
            else -> "closed"
        }
    }

    /** Why a pairing failed (WFAS3_PAIRF_*). */
    fun pairFailedText(status: Int): String = when (status) {
        1 -> "no answer in time"
        2 -> "the code or the PIN does not match"
        3 -> "the other device said no"
        4 -> "the other device does not hold the pairing key of this code: someone else may be answering"
        5 -> "the pairing window was used by another device"
        6 -> "no free place for one more pair"
        7 -> "a field of the pairing was wrong"
        8 -> "cancelled"
        9 -> "the two codes were said to be different"
        else -> "failed ($status)"
    }

    /** CONTROL_STATE (section 29.2). */
    fun controlStateText(state: Int): String = when (state) {
        0 -> "not granted"
        1 -> "granted"
        2 -> "refused"
        3 -> "revoked"
        4 -> "expired"
        5 -> "screen locked"
        6 -> "suspended"
        7 -> "permission lowered"
        8 -> "another viewer controls, or asks"
        9 -> "conditions gone"
        else -> "state $state"
    }
}

/** A writer of a command. */
private class Cmd(type: Int) {
    private val out = ByteArrayOutputStream().also { it.write(type) }
    fun u8(v: Int) = apply { out.write(v and 0xFF) }
    fun bool(v: Boolean) = u8(if (v) 1 else 0)
    fun u16(v: Int) = apply { out.write((v shr 8) and 0xFF); out.write(v and 0xFF) }
    fun u32(v: Int) = apply { u16(v ushr 16); u16(v and 0xFFFF) }
    fun i32(v: Int) = u32(v)
    fun u64(v: Long) = apply { u32((v ushr 32).toInt()); u32(v.toInt()) }
    fun bytes(b: ByteArray) = apply { out.write(b) }
    fun str16(b: ByteArray) = apply { u16(b.size); out.write(b) }
    fun done(): ByteArray = out.toByteArray()
}

/** A reader of an event. */
private class Rd(private val b: ByteArray) {
    var at = 1
    fun u8(): Int = b[at++].toInt() and 0xFF
    fun bool(): Boolean = u8() != 0
    fun u16(): Int = (u8() shl 8) or u8()
    fun u32(): Int = (u16() shl 16) or u16()
    fun i32(): Int = u32()
    fun u64(): Long = (u32().toLong() and 0xFFFFFFFFL shl 32) or (u32().toLong() and 0xFFFFFFFFL)
    fun bytes(n: Int): ByteArray = b.copyOfRange(at, at + n).also { at += n }
    fun str(): String = String(bytes(u16()), Charsets.UTF_8)
    fun rest(): ByteArray = b.copyOfRange(at, b.size).also { at = b.size }
}

/**
 * The host of this process: start, commands, and a thread that reads its
 * events and hands them to [listener], in order.
 */
class WfssHost(private val listener: (WfssEvent) -> Unit) {

    @Volatile
    private var running = false

    private var thread: Thread? = null

    /** Starts the native host on the archive in [dir] with the archive key. Returns a [WfssStart] code. */
    fun start(dir: String, archiveKey: ByteArray, name: String, home: String?): Int {
        val code = WfssNative.nativeStart(
            dir.toByteArray(Charsets.UTF_8),
            archiveKey,
            name32(name),
            (home ?: "").toByteArray(Charsets.UTF_8)
        )
        if (code != WfssStart.OK) return code
        running = true
        thread = Thread({ loop() }, "wfss-events").also {
            it.isDaemon = true
            it.start()
        }
        return code
    }

    fun stop() {
        running = false
        runCatching { WfssNative.nativeStop() }
        thread?.let { if (it !== Thread.currentThread()) runCatching { it.join(2_000) } }
        thread = null
    }

    private fun loop() {
        while (running) {
            val e = try {
                WfssNative.nativePoll(500)
            } catch (t: Throwable) {
                null
            } ?: continue
            if (e.isEmpty()) {
                running = false
                runCatching { listener(WfssEvent.Gone) }
                return
            }
            val decoded = runCatching { decode(e) }.getOrNull() ?: continue
            runCatching { listener(decoded) }.onFailure { WfssLog.d("host") { "listener: ${it.message}" } }
        }
    }

    private fun send(c: Cmd): Boolean = runCatching { WfssNative.nativeCommand(c.done()) }.getOrDefault(false)

    // ------------------------------------------------------------ commands

    /** The allowed local addresses, with their prefix (section 7.3). */
    fun links(addresses: List<Pair<InetAddress, Int>>) {
        val c = Cmd(0x01).u8(addresses.size.coerceAtMost(255))
        for ((a, prefix) in addresses.take(255)) {
            val raw = ByteArray(16)
            val v6 = a is Inet6Address
            if (v6) {
                System.arraycopy(a.address, 0, raw, 0, 16)
            } else {
                System.arraycopy(a.address, 0, raw, 12, 4)
            }
            c.bool(v6).bytes(raw).u8(prefix).u32(if (a is Inet6Address) a.scopeId else 0)
        }
        send(c)
    }

    /** The declared name, for pairing (WFAS v3 13.2). */
    fun name(name: String) = send(Cmd(0x02).bytes(name32(name)))

    /** What T can do now (policy.rs, Caps). */
    fun caps(
        width: Int,
        height: Int,
        maxFps: Int,
        maxBps: Long,
        video: Boolean,
        audio: Boolean,
        control: Boolean,
        lockSignal: Boolean,
        wholeDesktop: Boolean
    ) = send(
        Cmd(0x03).u16(width.coerceIn(16, 8192)).u16(height.coerceIn(16, 8192)).u16(maxFps.coerceIn(1, 144))
            .u32(maxBps.coerceIn(100_000L, Int.MAX_VALUE.toLong()).toInt())
            .bool(video).bool(audio).bool(control).bool(lockSignal).bool(wholeDesktop)
    )

    fun sharing(on: Boolean) = send(Cmd(0x04).bool(on))

    /** The settings of section 6.7 that this program shows. */
    fun settings(maxViewers: Int, multicast: Boolean, dscp: Boolean, superBlocked: Boolean, softwareOnly: Boolean) =
        send(Cmd(0x05).u8(maxViewers.coerceIn(1, 16)).bool(multicast).bool(dscp).bool(superBlocked).bool(softwareOnly))

    fun openWindow(pin: Boolean) = send(Cmd(0x06).u8(if (pin) Wfss.WINDOW_PIN else Wfss.WINDOW_CODE))

    fun closeWindow() = send(Cmd(0x07))

    fun pairWithCode(text: String, guest: Boolean, replaces: Int = -1) =
        send(Cmd(0x09).bool(guest).u32(replaces).str16(text.toByteArray(Charsets.US_ASCII)))

    fun pairWithPin(pin: String, beacon: WfssBeacon, guest: Boolean, replaces: Int = -1): Boolean {
        val digits = pin.filter { it.isDigit() }
        if (digits.length != 8) return false
        return send(
            Cmd(0x0A).bool(guest).u32(replaces).bytes(digits.toByteArray(Charsets.US_ASCII))
                .bytes(beacon.ip).u16(beacon.port).u32(beacon.used).bytes(beacon.nonce).bytes(beacon.rawName)
        )
    }

    fun confirmPairCode(same: Boolean) = send(Cmd(0x0B).bool(same))

    fun cancelPairing() = send(Cmd(0x0C))

    fun beacons(on: Boolean) = send(Cmd(0x0D).bool(on))

    fun watch(pair: Int, video: Boolean, audio: Boolean, control: Boolean, h265: Boolean, maxWidth: Int, maxHeight: Int, maxFps: Int) =
        send(
            Cmd(0x0E).u32(pair).bool(video).bool(audio).bool(control).bool(h265)
                .u16(maxWidth.coerceIn(16, 8192)).u16(maxHeight.coerceIn(16, 8192)).u16(maxFps.coerceIn(0, 144))
        )

    fun stopWatching(pair: Int) = send(Cmd(0x0F).u32(pair))

    fun rename(pair: Int, name: String) = send(Cmd(0x10).u32(pair).bytes(name32(name)))

    fun remove(pair: Int) = send(Cmd(0x11).u32(pair))

    fun keepPair(pair: Int) = send(Cmd(0x27).u32(pair))

    /**
     * The permissions of a pair (section 6.5): screen 0 to 2, control 0 to 2,
     * the limit of byte 790 (0 to 4) and bit 0 of byte 791. The host makes a
     * state that is not canonical so by lowering.
     */
    fun permission(pair: Int, screen: Int, control: Int, limit: Int, whileUsed: Boolean) =
        send(Cmd(0x12).u32(pair).u8(screen.coerceIn(0, 2)).u8(control.coerceIn(0, 2)).u8(limit.coerceIn(0, 4)).bool(whileUsed))

    /** The switch of control without confirmation (section 28.1), only from a gesture of the person. */
    fun unattended(on: Boolean) = send(Cmd(0x29).bool(on))

    /**
     * Milliseconds since the last physical input of this device, without
     * the input WFSS injected (section 28.1); null when it cannot be told,
     * and then the device counts as in use.
     */
    fun inUse(idleMs: Long?) = send(Cmd(0x28).u32(idleMs?.coerceIn(0L, 0xFFFFFFFEL)?.toInt() ?: -1))

    fun answer(id: Long, yes: Boolean) = send(Cmd(0x13).u64(id).bool(yes))

    fun controlYes(code: Int) = send(Cmd(0x14).u16(code))

    fun controlNo() = send(Cmd(0x15))

    fun requestControl(pair: Int) = send(Cmd(0x16).u32(pair))

    fun releaseControl(pair: Int) = send(Cmd(0x17).u32(pair))

    fun input(pair: Int, kind: Int, a: Int, b: Int) = send(Cmd(0x18).u32(pair).u8(kind).i32(a).i32(b))

    fun text(pair: Int, text: String) = send(Cmd(0x19).u32(pair).bytes(text.toByteArray(Charsets.UTF_8)))

    fun kick(viewer: Long) = send(Cmd(0x1A).u64(viewer))

    fun stopAll() = send(Cmd(0x1B))

    fun portal(viewer: Long, accepted: Boolean) = send(Cmd(0x1C).u64(viewer).bool(accepted))

    fun locked(on: Boolean) = send(Cmd(0x1D).bool(on))

    /** The shared monitors: stream id of the portal, logical position and size (section 31.3). */
    fun geometry(monitors: List<IntArray>) {
        val c = Cmd(0x1E).u8(monitors.size.coerceAtMost(16))
        for (m in monitors.take(16)) c.u32(m[0]).i32(m[1]).i32(m[2]).u32(m[3]).u32(m[4])
        send(c)
    }

    fun decoded(pair: Int, bytes: Int) = send(Cmd(0x1F).u32(pair).u32(bytes))

    fun decoderError(pair: Int) = send(Cmd(0x20).u32(pair))

    fun videoWanted(pair: Int, on: Boolean) = send(Cmd(0x21).u32(pair).bool(on))

    fun reaccept(pair: Int) = send(Cmd(0x22).u32(pair))

    /** "Stop and revoke" (section 28). */
    fun stopAndRevoke() = send(Cmd(0x23))

    fun networkChanged() = send(Cmd(0x24))

    fun conditionsGone() = send(Cmd(0x25))

    fun paused(pair: Int, on: Boolean) = send(Cmd(0x26).u32(pair).bool(on))

    /** A frame of the encoder of T, Annex B, tagged with the configuration it was made for. */
    fun video(config: Int, keyframe: Boolean, droppable: Boolean, captureUs: Long, data: ByteArray): Boolean =
        runCatching {
            WfssNative.nativeVideo(config, (if (keyframe) 1 else 0) or (if (droppable) 4 else 0), captureUs, data)
        }.getOrDefault(false)

    /** One Opus packet of the epoch in use. */
    fun audio(epoch: Int, position: Long, captureUs: Long, opus: ByteArray): Boolean =
        runCatching { WfssNative.nativeAudio(epoch, position, captureUs, opus) }.getOrDefault(false)

    companion object {
        /** Microseconds of the raw clock of the host: the capture instants. */
        fun nowUs(): Long = runCatching { WfssNative.nativeNowUs() }.getOrDefault(System.nanoTime() / 1000L)

        /** A name in 32 bytes of UTF-8, cut between characters. */
        fun name32(name: String): ByteArray {
            val out = ByteArray(32)
            var used = 0
            for (ch in name.codePoints()) {
                val b = String(Character.toChars(ch)).toByteArray(Charsets.UTF_8)
                if (used + b.size > 32) break
                System.arraycopy(b, 0, out, used, b.size)
                used += b.size
            }
            return out
        }

        fun decode(e: ByteArray): WfssEvent? {
            val r = Rd(e)
            return when (e[0].toInt() and 0xFF) {
                0x01 -> WfssEvent.Ready
                0x02 -> {
                    val n = r.u8()
                    WfssEvent.Pairs(List(n) {
                        val id = r.u32()
                        val guest = r.bool()
                        val suspect = r.bool()
                        val screen = r.u8()
                        val control = r.u8()
                        val limit = r.u8()
                        val whileUsed = r.bool()
                        val code = String(r.bytes(9), Charsets.US_ASCII)
                        val name = r.str()
                        WfssPair(id, guest, suspect, screen, control, limit, whileUsed, code, name, r.bool(), r.bool())
                    })
                }
                0x03 -> WfssEvent.Window(r.u8(), r.str(), r.str())
                0x04 -> WfssEvent.WindowClosed(r.u32().let { if (it < 0) 0 else it })
                0x05 -> {
                    val ip = r.bytes(16)
                    val port = r.u16()
                    val used = r.u32()
                    val nonce = r.bytes(16)
                    val raw = r.bytes(32)
                    WfssEvent.Beacon(WfssBeacon(ip, port, used, nonce, raw, r.str()))
                }
                0x07 -> WfssEvent.PairCode(r.u32())
                0x08 -> WfssEvent.Paired(r.u32(), r.bool(), r.str())
                0x09 -> WfssEvent.PairFailed(r.u32(), r.bool())
                0x0A -> WfssEvent.Question(r.u64(), r.u8(), r.u32(), r.bool(), r.bool(), r.str(), r.str(), r.str())
                0x0B -> WfssEvent.QuestionHide(r.u64())
                0x0C -> WfssEvent.Watch(r.u32(), r.u8(), r.u8(), r.u8(), r.u64())
                0x0D -> WfssEvent.VideoConfig(r.u32(), r.u8(), r.u8(), r.u16(), r.u16(), r.u8(), r.u16())
                0x0E -> WfssEvent.VideoFrame(r.u32(), r.u8(), r.u8(), r.u64(), r.rest())
                0x0F -> WfssEvent.AudioParams(r.u32(), r.u8(), r.u8(), r.u8(), r.u32())
                0x10 -> WfssEvent.AudioFrame(r.u32(), r.u8(), r.u64(), r.u64(), r.rest())
                0x11 -> {
                    val pair = r.u32()
                    val state = r.u8()
                    val epoch = r.u16()
                    val code = r.u16()
                    WfssEvent.Control(pair, state, epoch, if (code == 0xFFFF) null else code, r.bool(), r.bool())
                }
                0x12 -> {
                    val n = r.u8()
                    WfssEvent.Viewers(List(n) {
                        WfssViewer(r.u64(), r.u32(), r.bool(), r.bool(), r.bool(), r.bool(), r.bool(), r.str(), r.str())
                    })
                }
                0x13 -> WfssEvent.Encoder(r.bool(), r.u8(), r.u8(), r.u16(), r.u16(), r.u16(), r.u32().toLong() and 0xFFFFFFFFL, r.u8())
                0x14 -> WfssEvent.Encode(r.bool(), r.bool(), r.bool())
                0x15 -> WfssEvent.AudioEncoder(r.bool(), r.u8(), r.u8(), r.u8(), r.u32())
                0x16 -> {
                    val viewer = r.u64()
                    val input = when (r.u8()) {
                        1 -> WfssInject.Pointer(r.u32(), r.u32(), r.u32())
                        2 -> WfssInject.Button(r.u16(), r.bool())
                        3 -> WfssInject.Scroll(r.i32(), r.i32())
                        4 -> WfssInject.Key(r.u16(), r.bool())
                        5 -> WfssInject.Text(r.str())
                        else -> return null
                    }
                    WfssEvent.Inject(viewer, input)
                }
                0x17 -> WfssEvent.Portal(r.u64(), r.u8(), r.u8())
                0x18 -> WfssEvent.Alarm(r.u32(), r.u8() == 1)
                0x19 -> WfssEvent.Notice(r.u16(), r.u32(), r.str())
                0x1A -> WfssEvent.Bitrate(r.u32().toLong() and 0xFFFFFFFFL)
                0x1B -> WfssEvent.State(
                    r.u32(), r.u32().toLong() and 0xFFFFFFFFL, r.u16(), r.u8(), r.u8(), r.u16(), r.u16(),
                    r.u32().toLong() and 0xFFFFFFFFL, r.u32().toLong() and 0xFFFFFFFFL, r.u16(), r.u16()
                )
                0x1C -> WfssEvent.Sharing(r.bool(), r.u8())
                0x1D -> WfssEvent.Pause(r.u32(), r.u64())
                0x1E -> WfssEvent.Fatal(r.str())
                0x1F -> WfssEvent.ForgetAsked(r.u32())
                0x20 -> WfssEvent.Switch(r.bool(), r.bool())
                else -> null
            }
        }

        /** The IPv4 addresses with their prefix, as the host wants them. */
        fun linksOf(addresses: List<java.net.InterfaceAddress>): List<Pair<InetAddress, Int>> =
            addresses.filter { it.address is Inet4Address || it.address is Inet6Address }
                .map { it.address to it.networkPrefixLength.toInt() }
    }
}
