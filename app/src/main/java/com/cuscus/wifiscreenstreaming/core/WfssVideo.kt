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

import java.util.TreeMap
import kotlin.math.max
import kotlin.math.min

/**
 * The six bytes at the start of every keyframe: codec, rotation, width,
 * height. With them a keyframe alone is enough to open or reconfigure the
 * decoder and to turn the picture the right way.
 */
data class WfssDescriptor(val codec: Int, val rotation: Int, val width: Int, val height: Int) {

    val hevc: Boolean get() = codec == Wfss.CODEC_H265

    fun same(other: WfssDescriptor?): Boolean = other != null && other == this

    fun write(out: ByteArray, at: Int) {
        out[at] = codec.toByte()
        out[at + 1] = (rotation and 3).toByte()
        Bytes.put16(out, at + 2, width)
        Bytes.put16(out, at + 4, height)
    }

    override fun toString(): String =
        "${Wfss.codecName(codec)} ${width}x$height" + if (rotation != 0) " turned ${rotation * 90} degrees" else ""

    companion object {
        fun read(data: ByteArray, at: Int, length: Int): WfssDescriptor? {
            if (length - at < Wfss.DESCRIPTOR_SIZE || at + Wfss.DESCRIPTOR_SIZE > data.size) return null
            val codec = data[at].toInt() and 0xFF
            val rotation = data[at + 1].toInt() and 0xFF
            val width = Bytes.u16(data, at + 2)
            val height = Bytes.u16(data, at + 4)
            if (codec != Wfss.CODEC_H264 && codec != Wfss.CODEC_H265) return null
            if (rotation > 3 || width < 16 || height < 16) return null
            return WfssDescriptor(codec, rotation, width, height)
        }
    }
}

/**
 * Just enough of H.264 and H.265 to tell what an access unit holds: slices,
 * parameter sets, whether it is a keyframe, whether anything depends on it.
 */
object AnnexB {

    class Scan {
        var slices = 0
        var sps = false
        var pps = false
        var vps = false
        var key = false
        var referenced = false

        /** No other frame depends on this one: it can be dropped without consequences. */
        val discardable: Boolean get() = slices > 0 && !referenced && !key

        fun parameterSets(hevc: Boolean): Boolean = if (hevc) vps && sps && pps else sps && pps
    }

    /** Calls body with offset and length of every NAL unit, start codes excluded. */
    inline fun forEachNal(data: ByteArray, offset: Int, length: Int, body: (Int, Int) -> Unit) {
        val end = min(data.size, offset + length)
        var i = offset
        var start = -1
        while (i + 2 < end) {
            if (data[i].toInt() == 0 && data[i + 1].toInt() == 0 && data[i + 2].toInt() == 1) {
                if (start >= 0) {
                    var stop = i
                    while (stop > start && data[stop - 1].toInt() == 0) stop--
                    if (stop > start) body(start, stop - start)
                }
                i += 3
                start = i
            } else {
                i++
            }
        }
        if (start in 0 until end) {
            var stop = end
            while (stop > start && data[stop - 1].toInt() == 0) stop--
            if (stop > start) body(start, stop - start)
        }
    }

    fun scan(data: ByteArray, offset: Int, length: Int, hevc: Boolean): Scan {
        val out = Scan()
        forEachNal(data, offset, length) { at, _ ->
            val head = data[at].toInt() and 0xFF
            if (hevc) {
                val type = (head ushr 1) and 0x3F
                when {
                    type in 0..31 -> {
                        out.slices++
                        if (type in 16..21) out.key = true
                        // Even types below 16 are sub-layer non-reference pictures.
                        if (type >= 16 || type % 2 == 1) out.referenced = true
                    }
                    type == 32 -> out.vps = true
                    type == 33 -> out.sps = true
                    type == 34 -> out.pps = true
                }
            } else {
                val type = head and 0x1F
                when (type) {
                    1, 5 -> {
                        out.slices++
                        if (type == 5) out.key = true
                        if ((head ushr 5) and 3 != 0) out.referenced = true
                    }
                    7 -> out.sps = true
                    8 -> out.pps = true
                }
            }
        }
        return out
    }

    /** The parameter sets of an access unit, each with a four byte start code, or null when it has none. */
    fun parameterSets(data: ByteArray, offset: Int, length: Int, hevc: Boolean): ByteArray? {
        val out = java.io.ByteArrayOutputStream()
        forEachNal(data, offset, length) { at, size ->
            val head = data[at].toInt() and 0xFF
            val wanted = if (hevc) ((head ushr 1) and 0x3F) in 32..34 else (head and 0x1F) == 7 || (head and 0x1F) == 8
            if (wanted) {
                out.write(START)
                out.write(data, at, size)
            }
        }
        return if (out.size() == 0) null else out.toByteArray()
    }

    private val START = byteArrayOf(0, 0, 0, 1)
}

/**
 * One encoded frame waiting to be sent, and kept for a while after that in
 * case a piece has to be sent again.
 */
class WfssOutFrame(
    val config: Int,
    val flags: Int,
    val captureUs: Long,
    val data: ByteArray,
    val fragSize: Int
) {

    var number = -1L
    var queuedAtUs = 0L
    var sentAtUs = 0L
    var nextIndex = 0

    private var resentUs: LongArray? = null

    /**
     * True when this fragment may be sent again now: the same fragment is
     * not repeated more often than once every minGapUs, however many times
     * it is asked for.
     */
    fun mayResend(index: Int, nowUs: Long, minGapUs: Long): Boolean {
        if (index < 0 || index >= count) return false
        val stamps = resentUs ?: LongArray(count).also { resentUs = it }
        val last = stamps[index]
        if (last != 0L && nowUs - last < minGapUs) return false
        stamps[index] = nowUs
        return true
    }

    val count: Int = max(1, (data.size + fragSize - 1) / fragSize)

    val key: Boolean get() = flags and Wfss.FLAG_KEY != 0
    val discardable: Boolean get() = flags and Wfss.FLAG_DISCARDABLE != 0

    fun fragmentLength(index: Int): Int =
        if (index < count - 1) fragSize else data.size - (count - 1) * fragSize

    /** Overwrites the picture: called when nothing may send it again. */
    fun wipe() {
        data.fill(0)
    }

    /** Writes the body of a VIDEO datagram (everything after the common header) and returns its length. */
    fun writeFragment(index: Int, retransmit: Boolean, out: ByteArray, at: Int): Int {
        val size = fragmentLength(index)
        out[at] = config.toByte()
        out[at + 1] = (if (retransmit) flags or Wfss.FLAG_RETRANSMIT else flags).toByte()
        Bytes.put32(out, at + 2, number)
        Bytes.put16(out, at + 6, index)
        Bytes.put16(out, at + 8, count)
        Bytes.put32(out, at + 10, captureUs and 0xFFFFFFFFL)
        System.arraycopy(data, index * fragSize, out, at + Wfss.VIDEO_HEADER_SIZE, size)
        return Wfss.VIDEO_HEADER_SIZE + size
    }
}

/**
 * One frame being put back together on the receiving side.
 */
class WfssInFrame(val number: Long) {

    var config = -1
    var flags = 0
    var capture = 0L
    var count = -1
    var data: ByteArray? = null
    var lastSize = -1
    var got = 0
    var firstUs = 0L
    var lastUs = 0L
    var completeUs = 0L
    var arrivalsAtLast = 0L

    /** For each fragment: 0 missing, 1 here, 2 and up asked for again that many times minus one. */
    var state: ByteArray? = null
    var askedUs: LongArray? = null

    val complete: Boolean get() = count > 0 && got == count
    val key: Boolean get() = flags and Wfss.FLAG_KEY != 0
    val hasDescriptor: Boolean get() = flags and Wfss.FLAG_CONFIG != 0
    val discardable: Boolean get() = flags and Wfss.FLAG_DISCARDABLE != 0

    /** Bytes of the frame: all of it when complete, up to the first gap otherwise. */
    val length: Int
        get() {
            val marks = state ?: return 0
            if (count <= 0) return 0
            val size = (data?.size ?: 0) / max(1, count)
            if (complete) return (count - 1) * size + lastSize
            var i = 0
            while (i < count && marks[i].toInt() == HERE) i++
            return if (i == count) (count - 1) * size + lastSize else i * size
        }

    fun held(index: Int): Boolean = state?.let { it[index].toInt() == HERE } ?: false

    /** Overwrites the picture and lets go of everything: the frame is of no use any more. */
    fun wipe() {
        data?.fill(0)
        data = null
        state = null
        askedUs = null
    }

    companion object {
        const val HERE = 1
    }
}

/**
 * Puts frames back together from VIDEO datagrams and hands them over in
 * order. Missing pieces are asked for again while they can still arrive in
 * time; a frame that cannot be completed in time is given up, and the
 * transmitter is asked for a keyframe.
 *
 * Whatever a transmitter announces, what is held is bounded: fragments per
 * frame, frames ahead of the one being waited for, bytes in total.
 */
class WfssReassembler(private val fragSize: Int, private val out: Output) {

    interface Output {
        fun onFrame(frame: WfssInFrame, damaged: Boolean)
        fun onNack(config: Int, frames: LongArray, firsts: IntArray, counts: IntArray, entries: Int)
        fun onRecover(config: Int, reason: Int, lastGood: Long)
    }

    /** How long an ordinary frame may wait for its missing pieces. */
    var waitBudgetUs = 50_000L

    /** How long a keyframe may wait: it is worth more than a round trip. */
    var keyBudgetUs = 150_000L

    /** True: after a loss the last good picture stays until the next keyframe. False: decoding goes on with artefacts. */
    var freezeOnLoss = true

    var rttUs = 20_000L

    /** Time between pictures as they arrive: how long the end of the newest frame may take. */
    var frameIntervalUs = 16_667L

    var delivered = 0L
        private set
    var lostFrames = 0L
        private set
    var skippedFrames = 0L
        private set
    var repairedFragments = 0L
        private set
    var nacksSent = 0L
        private set
    var recoversSent = 0L
        private set

    /** Number of the last frame handed over whole. */
    var lastComplete = 0L
        private set

    /** True while the picture waits for a keyframe. */
    val frozen: Boolean get() = needKey && freezeOnLoss

    private val frames = TreeMap<Long, WfssInFrame>()
    private var heldBytes = 0L
    private var config = -1
    private var nextFrame = -1L
    private var newest = -1L
    private var newest32 = -1L
    private var needKey = true
    private var gapSinceUs = 0L
    private var arrivals = 0L
    private var firstPacketUs = 0L
    private var lastRecoverUs = 0L
    private var recoverReason = Wfss.RECOVER_START
    private var lastGood = 0L

    private val nackFrames = LongArray(255)
    private val nackFirsts = IntArray(255)
    private val nackCounts = IntArray(255)

    /** A VIDEO body, header excluded. */
    fun onVideo(body: ByteArray, length: Int, nowUs: Long) {
        if (length < Wfss.VIDEO_HEADER_SIZE + 1) return
        val cfg = body[0].toInt() and 0xFF
        val flags = body[1].toInt() and 0xFF
        val number32 = Bytes.u32(body, 2)
        val index = Bytes.u16(body, 6)
        val count = Bytes.u16(body, 8)
        val capture = Bytes.u32(body, 10)
        val size = length - Wfss.VIDEO_HEADER_SIZE

        if (count < 1 || count > MAX_FRAGMENTS || index >= count) return
        if (size > fragSize || (index < count - 1 && size != fragSize)) return
        arrivals++
        if (firstPacketUs == 0L) firstPacketUs = nowUs

        val number = if (newest < 0) number32 else newest + Bytes.diff32(number32, newest32)
        if (number < 0) return
        if (nextFrame >= 0 && number < nextFrame) return

        if (nextFrame >= 0 && number - nextFrame > MAX_AHEAD) {
            // Far ahead of what is awaited: what is in between will never be shown in time.
            restart(number, nowUs)
        }

        if (newest < 0 || number > newest) {
            newest = number
            newest32 = number32
        }

        var frame = frames[number]
        if (frame == null) {
            if (frames.size >= MAX_FRAMES || heldBytes + count.toLong() * fragSize > MAX_HELD_BYTES) {
                restart(number, nowUs)
            }
            frame = WfssInFrame(number)
            frame.config = cfg
            frame.flags = flags and Wfss.FLAG_RETRANSMIT.inv()
            frame.capture = capture
            frame.count = count
            frame.data = ByteArray(count * fragSize)
            frame.state = ByteArray(count)
            frame.firstUs = nowUs
            frames[number] = frame
            heldBytes += count.toLong() * fragSize
            if (nextFrame < 0) nextFrame = number
        } else if (frame.count != count || frame.config != cfg) {
            return
        }

        val marks = frame.state ?: return
        if (marks[index].toInt() == WfssInFrame.HERE) return
        val wasAsked = marks[index].toInt() > WfssInFrame.HERE
        marks[index] = WfssInFrame.HERE.toByte()
        System.arraycopy(body, Wfss.VIDEO_HEADER_SIZE, frame.data!!, index * fragSize, size)
        if (index == count - 1) frame.lastSize = size
        frame.got++
        frame.lastUs = nowUs
        frame.arrivalsAtLast = arrivals
        if (wasAsked || flags and Wfss.FLAG_RETRANSMIT != 0) repairedFragments++
        if (frame.complete) frame.completeUs = nowUs

        deliver(nowUs)
    }

    /** The decoder could not go on: nothing until the next keyframe, which is asked for. */
    fun decoderFailed(nowUs: Long) {
        WfssLog.d("rx-frames") { "decoder failed: asking for a keyframe" }
        needKey = true
        recoverReason = Wfss.RECOVER_DECODER
        lastRecoverUs = 0
        recover(nowUs)
    }

    fun tick(nowUs: Long) {
        deliver(nowUs)
        nack(nowUs)
        if (needKey && firstPacketUs != 0L) recover(nowUs)
    }

    /** Takes the frame out of what is held; its data stays with it. */
    private fun release(frame: WfssInFrame) {
        if (frames.remove(frame.number) != null) heldBytes -= frame.count.toLong() * fragSize
        if (heldBytes < 0) heldBytes = 0
    }

    /** Takes the frame out and overwrites its data. */
    private fun discard(frame: WfssInFrame) {
        release(frame)
        frame.wipe()
    }

    /** Overwrites every frame still held: the session is over. */
    fun wipeAll() {
        for (f in ArrayList(frames.values)) f.wipe()
        frames.clear()
        heldBytes = 0
        missingAskedAt.clear()
    }

    /** Gives up everything before number and waits for a keyframe again. */
    private fun restart(number: Long, nowUs: Long) {
        WfssLog.d("rx-frames") { "restart at frame $number: ${frames.size} held frames dropped, waiting for a keyframe" }
        skippedFrames += frames.size
        for (f in ArrayList(frames.values)) discard(f)
        frames.clear()
        heldBytes = 0
        missingAskedAt.clear()
        nextFrame = number
        needKey = true
        recoverReason = Wfss.RECOVER_LOST
        lastRecoverUs = 0
        gapSinceUs = 0
        recover(nowUs)
    }

    private fun budgetFor(frame: WfssInFrame?): Long {
        val base = if (frame != null && frame.key) max(keyBudgetUs, waitBudgetUs) else waitBudgetUs
        // The newest frame has no newer one to show its end is missing: that is
        // only known once it stayed quiet for tailWait, and the NACK for it
        // still needs its round trip after that.
        return if (frame != null && frame.number >= newest) base + tailWait() else base
    }

    /**
     * How long the newest frame stays quiet before the pieces after its last
     * arrival count as lost: the sender spreads a frame over most of a frame
     * interval, so a little more than that, within bounds.
     */
    private fun tailWait(): Long = frameIntervalUs.coerceIn(2 * LOSS_WAIT_US, MAX_TAIL_WAIT_US)

    /** Since when the awaited frame has had nothing new: a frame still arriving is not late. */
    private fun quietSince(frame: WfssInFrame?, nowUs: Long): Long {
        if (gapSinceUs == 0L) gapSinceUs = nowUs
        return if (frame != null && frame.lastUs > gapSinceUs) frame.lastUs else gapSinceUs
    }

    private fun deliver(nowUs: Long) {
        while (nextFrame >= 0) {
            val frame = frames[nextFrame]
            if (frame != null && frame.complete) {
                gapSinceUs = 0
                if (frame.key) {
                    config = frame.config
                    needKey = false
                } else if ((needKey && freezeOnLoss) || frame.config != config) {
                    // Cannot be decoded without what was lost before it.
                    skippedFrames++
                    if (frame.config != config) needKey = true
                    discard(frame)
                    nextFrame++
                    continue
                }
                release(frame)
                delivered++
                lastComplete = frame.number
                lastGood = frame.number
                nextFrame++
                // From here the data belongs to the output, which wipes it when done with it.
                out.onFrame(frame, false)
                frame.data = null
                frame.state = null
                continue
            }

            // The awaited frame is not whole. Nothing to do until something newer shows it is late.
            if (frame == null && newest <= nextFrame) return
            val waited = nowUs - quietSince(frame, nowUs)
            if (waited < budgetFor(frame) && newest - nextFrame <= MAX_LATE_FRAMES) return

            // Late: given up.
            gapSinceUs = 0
            missingAskedAt.remove(nextFrame)
            if (frame != null && frame.discardable && !needKey) {
                skippedFrames++
                discard(frame)
                nextFrame++
                continue
            }
            lostFrames++
            if (frame != null && !freezeOnLoss && frame.config == config && frame.length > 0) {
                // Frame rate profile: what arrived is decoded, artefacts and all.
                release(frame)
                out.onFrame(frame, true)
                frame.data = null
                frame.state = null
            } else if (frame != null) {
                discard(frame)
            }
            needKey = true
            recoverReason = Wfss.RECOVER_LOST
            lastRecoverUs = 0
            nextFrame++
            recover(nowUs)
        }
    }

    private fun recover(nowUs: Long) {
        if (!needKey) return
        // At the start the first keyframe is on its way: asked for only if it does not come.
        if (recoverReason == Wfss.RECOVER_START && nowUs - firstPacketUs < START_GRACE_US) return
        val every = max(RECOVER_MIN_US, rttUs * 2)
        if (lastRecoverUs != 0L && nowUs - lastRecoverUs < every) return
        lastRecoverUs = nowUs
        recoversSent++
        WfssLog.d("rx-frames") { "RECOVER sent (reason $recoverReason, last good frame $lastGood)" }
        out.onRecover(max(0, config), recoverReason, lastGood)
    }

    private fun nack(nowUs: Long) {
        if (nextFrame < 0 || newest < nextFrame) return
        var entries = 0
        val limit = nackFrames.size
        val settledGap = arrivals

        var number = nextFrame
        val last = newest
        while (number <= last && entries < limit) {
            val frame = frames[number]
            if (frame == null) {
                // Nothing of this frame arrived, and a newer one did: asked for whole, at most twice.
                val after = frames.higherEntry(number)?.value
                if (after != null && nowUs - after.firstUs >= LOSS_WAIT_US) {
                    val asked = missingAskedAt[number]
                    val times = asked?.ushr(48)?.toInt() ?: 0
                    val at = asked?.and(0xFFFFFFFFFFFFL) ?: 0L
                    val left = budgetFor(null) - (nowUs - after.firstUs)
                    if (times < MAX_ASKS && (times == 0 || nowUs - at >= rttUs + LOSS_WAIT_US) && left > rttUs) {
                        missingAskedAt[number] = ((times + 1).toLong() shl 48) or (nowUs and 0xFFFFFFFFFFFFL)
                        nackFrames[entries] = number and 0xFFFFFFFFL
                        nackFirsts[entries] = 0
                        nackCounts[entries] = Wfss.NACK_TO_END
                        entries++
                    }
                }
                number++
                continue
            }
            val marks = frame.state
            if (frame.complete || marks == null) {
                number++
                continue
            }
            val asked = frame.askedUs ?: LongArray(frame.count).also { frame.askedUs = it }
            val left = budgetFor(frame) - (nowUs - frame.lastUs)
            // A piece counts as lost 5 ms after the last arrival or three packets later.
            val settled = nowUs - frame.lastUs >= LOSS_WAIT_US || settledGap - frame.arrivalsAtLast >= LOSS_PACKETS
            if (!settled || left <= rttUs) {
                number++
                continue
            }
            // Pieces after the last one that arrived are known missing once a newer
            // frame began, or once the newest frame stayed quiet long enough: on a
            // still screen the next frame may be far away, and a lost last piece
            // must be asked for, not turned into a keyframe.
            var top = frame.count - 1
            if (number >= last && nowUs - frame.lastUs < tailWait()) {
                top = -1
                for (i in frame.count - 1 downTo 0) {
                    if (marks[i].toInt() == WfssInFrame.HERE) {
                        top = i
                        break
                    }
                }
            }
            var i = 0
            while (i <= top && entries < limit) {
                if (marks[i].toInt() == WfssInFrame.HERE) {
                    i++
                    continue
                }
                val start = i
                while (i <= top && marks[i].toInt() != WfssInFrame.HERE) i++
                // Each piece at most twice, and not again before the first answer had time to come.
                var due = false
                for (j in start until i) {
                    val times = max(0, marks[j].toInt() - WfssInFrame.HERE)
                    if (times < MAX_ASKS && (asked[j] == 0L || nowUs - asked[j] >= rttUs + LOSS_WAIT_US)) {
                        due = true
                        break
                    }
                }
                if (!due) continue
                for (j in start until i) {
                    val times = max(0, marks[j].toInt() - WfssInFrame.HERE)
                    if (times < MAX_ASKS) marks[j] = (WfssInFrame.HERE + times + 1).toByte()
                    asked[j] = nowUs
                }
                nackFrames[entries] = number and 0xFFFFFFFFL
                nackFirsts[entries] = start
                nackCounts[entries] = i - start
                entries++
            }
            number++
        }
        if (missingAskedAt.size > 64) missingAskedAt.keys.removeIf { it < nextFrame }
        if (entries > 0) {
            nacksSent += entries
            out.onNack(max(0, config), nackFrames, nackFirsts, nackCounts, entries)
        }
    }

    private val missingAskedAt = HashMap<Long, Long>()

    private companion object {
        const val MAX_FRAGMENTS = 8192
        const val MAX_FRAMES = 256
        const val MAX_AHEAD = 512L
        const val MAX_LATE_FRAMES = 30L
        const val MAX_HELD_BYTES = 64L * 1024 * 1024
        const val LOSS_WAIT_US = 5_000L
        const val LOSS_PACKETS = 3L
        const val MAX_ASKS = 2
        const val RECOVER_MIN_US = 250_000L
        const val START_GRACE_US = 400_000L
        const val MAX_TAIL_WAIT_US = 40_000L
    }
}

/**
 * What the receiver measures of the media that arrives, turned every 50 ms
 * into a REPORT: packets received and lost, bytes, queue delay, and the echo
 * of the last send time for the round trip.
 */
class WfssArrivals {

    private var highest = -1L
    private var intervalHighest = -1L
    private var received = 0
    private var bytes = 0L
    private var intervalStartUs = 0L
    private var intervalMin = Long.MAX_VALUE

    private var transitZero = Long.MIN_VALUE
    private val baseMin = LongArray(BASE_SECONDS) { Long.MAX_VALUE }
    private val baseId = LongArray(BASE_SECONDS) { -1L }

    private var echo = 0L
    private var echoArrivedUs = 0L

    fun onPacket(number: Long, sendTime: Long, length: Int, nowUs: Long) {
        if (intervalStartUs == 0L) intervalStartUs = nowUs
        if (number > highest) highest = number
        if (intervalHighest < 0) intervalHighest = number - 1
        received++
        bytes += length

        // Clocks are not shared: only the changes of arrival minus send time count.
        val raw = (nowUs - sendTime) and 0xFFFFFFFFL
        if (transitZero == Long.MIN_VALUE) transitZero = raw
        val transit = Bytes.diff32(raw, transitZero)
        if (transit < intervalMin) intervalMin = transit
        val second = nowUs / 1_000_000L
        val slot = (second % BASE_SECONDS).toInt()
        if (baseId[slot] != second) {
            baseId[slot] = second
            baseMin[slot] = transit
        } else if (transit < baseMin[slot]) {
            baseMin[slot] = transit
        }

        echo = sendTime
        echoArrivedUs = nowUs
    }

    fun report(nowUs: Long, lastComplete: Long): WfssReport {
        val second = nowUs / 1_000_000L
        var base = Long.MAX_VALUE
        for (i in 0 until BASE_SECONDS) {
            if (baseId[i] >= 0 && second - baseId[i] < BASE_SECONDS && baseMin[i] < base) base = baseMin[i]
        }
        val queue = if (base == Long.MAX_VALUE || intervalMin == Long.MAX_VALUE) 0L else max(0L, intervalMin - base)
        val expected = if (intervalHighest < 0) received.toLong() else max(0L, highest - intervalHighest)
        val lost = max(0L, expected - received).coerceAtMost(0xFFFF)
        val interval = if (intervalStartUs == 0L) 0L else (nowUs - intervalStartUs) / 1000L
        val hold = if (echoArrivedUs == 0L) 0L else (nowUs - echoArrivedUs) / 100L

        val report = WfssReport(
            highest = max(0L, highest),
            received = received.coerceAtMost(0xFFFF),
            lost = lost.toInt(),
            bytes = bytes,
            intervalMs = interval.toInt().coerceIn(0, 0xFFFF),
            queueDelay = (queue / 100L).coerceIn(0L, 0xFFFFL).toInt(),
            echo = echo,
            hold = hold.coerceIn(0L, 0xFFFFL).toInt(),
            lastComplete = lastComplete
        )
        intervalHighest = highest
        received = 0
        bytes = 0
        intervalStartUs = nowUs
        intervalMin = Long.MAX_VALUE
        return report
    }

    private companion object {
        const val BASE_SECONDS = 10
    }
}
