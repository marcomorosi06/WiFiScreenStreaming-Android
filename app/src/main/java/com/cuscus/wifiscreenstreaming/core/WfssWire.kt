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

/**
 * WFSS v1 on the wire: constants, the typed messages of the control channel
 * and the bodies of the media datagrams that are not video.
 *
 * Every number is big-endian. Messages are a type byte followed by fields
 * `id u8 | length u16 | value`; unknown types and unknown fields are
 * ignored, so later additions do not break older peers.
 */
object Wfss {

    const val MAGIC = 0x57535334
    const val LEGACY_MAGIC = 0x57535333
    const val VERSION = 1

    const val ROLE_TRANSMIT = 1
    const val ROLE_RECEIVE = 2

    const val CODEC_H264 = 1
    const val CODEC_H265 = 2

    fun codecBit(codec: Int): Int = if (codec in CODEC_H264..CODEC_H265) 1 shl (codec - 1) else 0

    fun codecName(codec: Int): String = when (codec) {
        CODEC_H264 -> "H.264"
        CODEC_H265 -> "H.265"
        else -> "codec $codec"
    }

    const val FEATURE_RETRANSMIT = 0x0001
    const val FEATURE_PARITY = 0x0002
    const val FEATURE_MEDIA_CRYPTO = 0x0004
    const val FEATURE_OPUS = 0x0008
    const val FEATURE_INPUT = 0x0010
    const val FEATURE_AUDIO = 0x0020
    const val FEATURE_VIDEO = 0x0040

    const val STREAM_VIDEO = 1
    const val STREAM_AUDIO = 2
    const val STREAM_INPUT = 4

    const val MSG_CAPS = 0x20
    const val MSG_START = 0x21
    const val MSG_MEDIA = 0x22
    const val MSG_CONFIG = 0x23
    const val MSG_STATE = 0x24
    const val MSG_PREFS = 0x25
    const val MSG_AUDIO = 0x26
    const val MSG_AUDIO_OK = 0x27
    const val MSG_CLOCK = 0x28
    const val MSG_BYE = 0x2F

    const val BYE_NORMAL = 0
    const val BYE_REKEY = 1
    const val BYE_BUSY = 2
    const val BYE_REFUSED = 3
    const val BYE_ERROR = 4

    const val STATE_STARVED = 1
    const val STATE_PAUSED = 2

    const val AUDIO_PCM = 0
    const val AUDIO_OPUS = 1

    const val DATAGRAM_DEFAULT = 1200
    const val DATAGRAM_MIN = 576
    const val DATAGRAM_MAX = 1400

    const val MEDIA_MAGIC = 0x53
    const val HEADER_SIZE = 12
    const val TAG_SIZE = 16

    const val MEDIA_VIDEO = 1
    const val MEDIA_PARITY = 2
    const val MEDIA_REPORT = 3
    const val MEDIA_NACK = 4
    const val MEDIA_RECOVER = 5
    const val MEDIA_PROBE = 6
    const val MEDIA_PUNCH = 7

    const val VIDEO_HEADER_SIZE = 14
    const val DESCRIPTOR_SIZE = 6

    const val FLAG_KEY = 0x01
    const val FLAG_CONFIG = 0x02
    const val FLAG_DISCARDABLE = 0x04
    const val FLAG_RETRANSMIT = 0x08
    const val FLAG_INTRA_REFRESH = 0x10

    const val REPORT_BODY_SIZE = 26
    const val NACK_ENTRY_SIZE = 8
    const val NACK_TO_END = 0xFFFF
    const val RECOVER_BODY_SIZE = 6

    const val RECOVER_LOST = 1
    const val RECOVER_DECODER = 2
    const val RECOVER_START = 3

    /** Bytes of frame data in one VIDEO datagram of this size: header, video header and tag taken away. */
    fun videoPayload(datagram: Int): Int = datagram - HEADER_SIZE - VIDEO_HEADER_SIZE - TAG_SIZE

    /** NACK entries that fit in one datagram of this size. */
    fun nackEntries(datagram: Int): Int = minOf(255, (datagram - HEADER_SIZE - TAG_SIZE - 2) / NACK_ENTRY_SIZE)
}

/** Big-endian helpers on byte arrays. Callers check the bounds. */
object Bytes {

    fun u16(data: ByteArray, at: Int): Int =
        ((data[at].toInt() and 0xFF) shl 8) or (data[at + 1].toInt() and 0xFF)

    fun u32(data: ByteArray, at: Int): Long =
        ((data[at].toLong() and 0xFF) shl 24) or
            ((data[at + 1].toLong() and 0xFF) shl 16) or
            ((data[at + 2].toLong() and 0xFF) shl 8) or
            (data[at + 3].toLong() and 0xFF)

    fun put16(out: ByteArray, at: Int, value: Int) {
        out[at] = (value ushr 8).toByte()
        out[at + 1] = value.toByte()
    }

    fun put32(out: ByteArray, at: Int, value: Long) {
        out[at] = (value ushr 24).toByte()
        out[at + 1] = (value ushr 16).toByte()
        out[at + 2] = (value ushr 8).toByte()
        out[at + 3] = value.toByte()
    }

    /** a - b on 32 bit counters that wrap, as a signed distance. */
    fun diff32(a: Long, b: Long): Long = ((a - b) and 0xFFFFFFFFL).toInt().toLong()
}

class TlvWriter(type: Int) {

    private val out = java.io.ByteArrayOutputStream(64).also { it.write(type) }

    private fun head(id: Int, size: Int): TlvWriter {
        out.write(id)
        out.write(size ushr 8)
        out.write(size)
        return this
    }

    fun u8(id: Int, value: Int): TlvWriter {
        head(id, 1)
        out.write(value)
        return this
    }

    fun u16(id: Int, value: Int): TlvWriter {
        head(id, 2)
        out.write(value ushr 8)
        out.write(value)
        return this
    }

    fun u32(id: Int, value: Long): TlvWriter {
        head(id, 4)
        val b = ByteArray(4)
        Bytes.put32(b, 0, value.coerceIn(0L, 0xFFFFFFFFL))
        out.write(b)
        return this
    }

    fun bytes(id: Int, value: ByteArray): TlvWriter {
        val size = minOf(value.size, 0xFFFF)
        head(id, size)
        out.write(value, 0, size)
        return this
    }

    fun text(id: Int, value: String): TlvWriter = bytes(id, value.toByteArray(Charsets.UTF_8))

    fun build(): ByteArray = out.toByteArray()
}

class TlvReader(data: ByteArray) {

    private val fields = HashMap<Int, ByteArray>()

    init {
        var at = 1
        while (at < data.size) {
            if (at + 3 > data.size) throw WssProtocolException("truncated control field")
            val id = data[at].toInt() and 0xFF
            val size = Bytes.u16(data, at + 1)
            at += 3
            if (at + size > data.size) throw WssProtocolException("control field longer than the message")
            fields[id] = data.copyOfRange(at, at + size)
            at += size
        }
    }

    fun has(id: Int): Boolean = fields.containsKey(id)

    fun bytes(id: Int): ByteArray? = fields[id]

    fun number(id: Int, fallback: Long): Long {
        val raw = fields[id] ?: return fallback
        if (raw.isEmpty() || raw.size > 8) return fallback
        var v = 0L
        for (b in raw) v = (v shl 8) or (b.toLong() and 0xFF)
        return v
    }

    fun int(id: Int, fallback: Int): Int {
        val raw = fields[id] ?: return fallback
        // Never more than 31 bits from the other side: no negative sizes.
        if (raw.isEmpty() || raw.size > 4) return fallback
        return number(id, fallback.toLong()).coerceIn(0L, Int.MAX_VALUE.toLong()).toInt()
    }

    fun text(id: Int): String? = fields[id]?.let { String(it, Charsets.UTF_8) }
}

sealed class WfssControl {

    abstract fun encode(): ByteArray

    companion object {

        fun isControl(type: Int): Boolean = type in 0x20..0x2F

        /** The message, or null for a type this version does not know. */
        fun decode(raw: ByteArray): WfssControl? {
            if (raw.isEmpty()) return null
            val r = TlvReader(raw)
            return when (raw[0].toInt() and 0xFF) {
                Wfss.MSG_CAPS -> WfssCaps.read(r)
                Wfss.MSG_START -> WfssStart(r.int(0x01, 0))
                Wfss.MSG_MEDIA -> WfssMedia.read(r)
                Wfss.MSG_CONFIG -> WfssConfig.read(r)
                Wfss.MSG_STATE -> WfssState.read(r)
                Wfss.MSG_PREFS -> WfssPrefsMessage.read(r)
                Wfss.MSG_AUDIO -> WfssAudio.read(r)
                Wfss.MSG_AUDIO_OK -> WfssAudioOk.read(r)
                Wfss.MSG_CLOCK -> WfssClock.read(r)
                Wfss.MSG_BYE -> WfssBye.read(r)
                else -> null
            }
        }
    }
}

data class WfssCaps(
    val roles: Int,
    val codecs: Int,
    val maxWidth: Int,
    val maxHeight: Int,
    val maxFps: Int,
    val features: Int,
    val maxDatagram: Int,
    val name: String
) : WfssControl() {

    fun has(feature: Int): Boolean = features and feature != 0

    override fun encode(): ByteArray {
        val limits = ByteArray(6)
        Bytes.put16(limits, 0, maxWidth.coerceIn(0, 0xFFFF))
        Bytes.put16(limits, 2, maxHeight.coerceIn(0, 0xFFFF))
        Bytes.put16(limits, 4, maxFps.coerceIn(0, 0xFFFF))
        return TlvWriter(Wfss.MSG_CAPS)
            .u8(0x01, roles)
            .u8(0x02, codecs)
            .bytes(0x03, limits)
            .u16(0x04, features)
            .u16(0x05, maxDatagram.coerceIn(0, 0xFFFF))
            .text(0x06, WssText.clean(name))
            .build()
    }

    companion object {
        fun read(r: TlvReader): WfssCaps {
            val limits = r.bytes(0x03)
            val sized = limits != null && limits.size >= 6
            return WfssCaps(
                roles = r.int(0x01, 0),
                codecs = r.int(0x02, 0),
                maxWidth = if (sized) Bytes.u16(limits, 0) else 0,
                maxHeight = if (sized) Bytes.u16(limits, 2) else 0,
                maxFps = if (sized) Bytes.u16(limits, 4) else 0,
                features = r.int(0x04, 0),
                maxDatagram = r.int(0x05, Wfss.DATAGRAM_DEFAULT),
                name = WssText.clean(r.text(0x06))
            )
        }
    }
}

data class WfssStart(val streams: Int) : WfssControl() {

    val video: Boolean get() = streams and Wfss.STREAM_VIDEO != 0
    val audio: Boolean get() = streams and Wfss.STREAM_AUDIO != 0
    val input: Boolean get() = streams and Wfss.STREAM_INPUT != 0

    override fun encode(): ByteArray = TlvWriter(Wfss.MSG_START).u8(0x01, streams).build()
}

data class WfssMedia(val port: Int, val sessionId: Int, val verified: Boolean, val datagram: Int) : WfssControl() {

    override fun encode(): ByteArray = TlvWriter(Wfss.MSG_MEDIA)
        .u16(0x01, port)
        .u16(0x02, sessionId)
        .u8(0x03, if (verified) 1 else 0)
        .u16(0x04, datagram)
        .build()

    companion object {
        fun read(r: TlvReader): WfssMedia {
            val port = r.int(0x01, 0)
            if (port !in 1..65535) throw WssProtocolException("the transmitter announced no valid media port")
            return WfssMedia(port, r.int(0x02, 0) and 0xFFFF, r.int(0x03, 0) != 0, r.int(0x04, Wfss.DATAGRAM_DEFAULT))
        }
    }
}

class WfssConfig(
    val number: Int,
    val codec: Int,
    val width: Int,
    val height: Int,
    val rotation: Int,
    val fps: Int,
    val parameterSets: ByteArray
) : WfssControl() {

    override fun encode(): ByteArray = TlvWriter(Wfss.MSG_CONFIG)
        .u8(0x01, number)
        .u8(0x02, codec)
        .u16(0x03, width)
        .u16(0x04, height)
        .u8(0x05, rotation)
        .u16(0x06, fps)
        .bytes(0x07, parameterSets)
        .build()

    companion object {
        fun read(r: TlvReader): WfssConfig = WfssConfig(
            number = r.int(0x01, 0) and 0xFF,
            codec = r.int(0x02, 0),
            width = r.int(0x03, 0),
            height = r.int(0x04, 0),
            rotation = r.int(0x05, 0) and 3,
            fps = r.int(0x06, 0),
            parameterSets = r.bytes(0x07) ?: ByteArray(0)
        )
    }
}

data class WfssState(
    val bitrate: Long,
    val fps: Int,
    val scale: Int,
    val width: Int,
    val height: Int,
    val flags: Int,
    val estimate: Long,
    val audioEncoding: Int,
    val audioBitrate: Long,
    val lossPermille: Int,
    /** Round trip in units of 100 microseconds. */
    val rtt: Int
) : WfssControl() {

    val rttUs: Long get() = rtt * 100L
    val starved: Boolean get() = flags and Wfss.STATE_STARVED != 0
    val paused: Boolean get() = flags and Wfss.STATE_PAUSED != 0

    override fun encode(): ByteArray = TlvWriter(Wfss.MSG_STATE)
        .u32(0x01, bitrate)
        .u16(0x02, fps)
        .u8(0x03, scale.coerceIn(0, 255))
        .u16(0x04, width)
        .u16(0x05, height)
        .u8(0x06, flags)
        .u32(0x07, estimate)
        .u8(0x08, audioEncoding)
        .u32(0x09, audioBitrate)
        .u16(0x0A, lossPermille.coerceIn(0, 0xFFFF))
        .u16(0x0B, rtt.coerceIn(0, 0xFFFF))
        .build()

    companion object {
        fun read(r: TlvReader): WfssState = WfssState(
            bitrate = r.number(0x01, 0),
            fps = r.int(0x02, 0),
            scale = r.int(0x03, 100),
            width = r.int(0x04, 0),
            height = r.int(0x05, 0),
            flags = r.int(0x06, 0),
            estimate = r.number(0x07, 0),
            audioEncoding = r.int(0x08, Wfss.AUDIO_PCM),
            audioBitrate = r.number(0x09, 0),
            lossPermille = r.int(0x0A, 0),
            rtt = r.int(0x0B, 0)
        )
    }
}

/**
 * Preferences: what a person asked for on one side. Null fields were not
 * asked for. A profile of 0 means no profile was asked for.
 */
data class WfssPrefsMessage(
    val profile: Int,
    val scale: WfssDim?,
    val fps: WfssDim?,
    val bitrate: WfssDim?,
    val audio: WfssAudioPref?
) : WfssControl() {

    override fun encode(): ByteArray {
        val w = TlvWriter(Wfss.MSG_PREFS)
        if (profile != 0) w.u8(0x01, profile)
        scale?.let { w.bytes(0x02, it.encode()) }
        fps?.let { w.bytes(0x03, it.encode()) }
        bitrate?.let { w.bytes(0x04, it.encode()) }
        audio?.let {
            val b = ByteArray(5)
            b[0] = it.mode.toByte()
            Bytes.put32(b, 1, it.bitrate.coerceIn(0L, 0xFFFFFFFFL))
            w.bytes(0x05, b)
        }
        return w.build()
    }

    companion object {
        fun read(r: TlvReader): WfssPrefsMessage {
            val audio = r.bytes(0x05)?.takeIf { it.size >= 5 }?.let {
                val mode = it[0].toInt() and 0xFF
                WfssAudioPref(if (mode in WfssAudioPref.AUTO..WfssAudioPref.OPUS) mode else WfssAudioPref.AUTO, Bytes.u32(it, 1))
            }
            return WfssPrefsMessage(
                profile = r.int(0x01, 0),
                scale = r.bytes(0x02)?.let { WfssDim.decode(it) },
                fps = r.bytes(0x03)?.let { WfssDim.decode(it) },
                bitrate = r.bytes(0x04)?.let { WfssDim.decode(it) },
                audio = audio
            )
        }
    }
}

data class WfssAudio(
    val port: Int,
    val sampleRate: Int,
    val channels: Int,
    val encoding: Int,
    val bitrate: Long,
    val lastSeq: Int,
    val payloadChannels: Int
) : WfssControl() {

    override fun encode(): ByteArray = TlvWriter(Wfss.MSG_AUDIO)
        .u16(0x01, port)
        .u32(0x02, sampleRate.toLong())
        .u8(0x03, channels)
        .u8(0x04, encoding)
        .u32(0x05, bitrate)
        .u16(0x06, lastSeq)
        .u8(0x07, payloadChannels)
        .build()

    companion object {
        fun read(r: TlvReader): WfssAudio {
            val channels = r.int(0x03, 2)
            return WfssAudio(
                port = r.int(0x01, 0),
                sampleRate = r.int(0x02, 48000),
                channels = channels,
                encoding = r.int(0x04, Wfss.AUDIO_PCM),
                bitrate = r.number(0x05, 0),
                lastSeq = r.int(0x06, 0) and 0xFFFF,
                payloadChannels = r.int(0x07, channels)
            )
        }
    }
}

data class WfssAudioOk(val encoding: Int, val accepted: Boolean) : WfssControl() {

    override fun encode(): ByteArray = TlvWriter(Wfss.MSG_AUDIO_OK)
        .u8(0x01, encoding)
        .u8(0x02, if (accepted) 1 else 0)
        .build()

    companion object {
        fun read(r: TlvReader): WfssAudioOk = WfssAudioOk(r.int(0x01, Wfss.AUDIO_PCM), r.int(0x02, 1) != 0)
    }
}

data class WfssClock(val captureTime: Long, val samplePosition: Long) : WfssControl() {

    override fun encode(): ByteArray = TlvWriter(Wfss.MSG_CLOCK)
        .u32(0x01, captureTime and 0xFFFFFFFFL)
        .u32(0x02, samplePosition and 0xFFFFFFFFL)
        .build()

    companion object {
        fun read(r: TlvReader): WfssClock = WfssClock(r.number(0x01, 0), r.number(0x02, 0))
    }
}

data class WfssBye(val reason: Int, val text: String) : WfssControl() {

    override fun encode(): ByteArray = TlvWriter(Wfss.MSG_BYE)
        .u8(0x01, reason)
        .text(0x02, WssText.clean(text, 200))
        .build()

    companion object {
        fun read(r: TlvReader): WfssBye = WfssBye(r.int(0x01, Wfss.BYE_NORMAL), WssText.clean(r.text(0x02), 200))
    }
}

/**
 * Body of a REPORT datagram, everything after the common header: what the
 * receiver saw in the last interval.
 */
class WfssReport(
    val highest: Long,
    val received: Int,
    val lost: Int,
    val bytes: Long,
    val intervalMs: Int,
    /** Queue delay of the interval in units of 100 microseconds. */
    val queueDelay: Int,
    /** Send time of the last packet received, echoed back. */
    val echo: Long,
    /** Time between that arrival and this report, in units of 100 microseconds. */
    val hold: Int,
    val lastComplete: Long
) {

    val queueDelayUs: Long get() = queueDelay * 100L

    fun write(out: ByteArray, at: Int): Int {
        Bytes.put32(out, at, highest and 0xFFFFFFFFL)
        Bytes.put16(out, at + 4, received.coerceIn(0, 0xFFFF))
        Bytes.put16(out, at + 6, lost.coerceIn(0, 0xFFFF))
        Bytes.put32(out, at + 8, bytes.coerceIn(0L, 0xFFFFFFFFL))
        Bytes.put16(out, at + 12, intervalMs.coerceIn(0, 0xFFFF))
        Bytes.put16(out, at + 14, queueDelay.coerceIn(0, 0xFFFF))
        Bytes.put32(out, at + 16, echo and 0xFFFFFFFFL)
        Bytes.put16(out, at + 20, hold.coerceIn(0, 0xFFFF))
        Bytes.put32(out, at + 22, lastComplete and 0xFFFFFFFFL)
        return Wfss.REPORT_BODY_SIZE
    }

    companion object {
        fun read(data: ByteArray, at: Int, length: Int): WfssReport? {
            if (length - at < Wfss.REPORT_BODY_SIZE) return null
            return WfssReport(
                highest = Bytes.u32(data, at),
                received = Bytes.u16(data, at + 4),
                lost = Bytes.u16(data, at + 6),
                bytes = Bytes.u32(data, at + 8),
                intervalMs = Bytes.u16(data, at + 12),
                queueDelay = Bytes.u16(data, at + 14),
                echo = Bytes.u32(data, at + 16),
                hold = Bytes.u16(data, at + 20),
                lastComplete = Bytes.u32(data, at + 22)
            )
        }
    }
}
