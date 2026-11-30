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

import kotlin.math.max
import kotlin.math.min

/**
 * What a person chooses to protect when the network is not enough. The
 * profile decides the order in which frame rate, quality and resolution
 * are given up.
 */
enum class WfssProfile(val id: Int, val label: String, val hint: String) {
    READING(1, "Reading", "keeps the picture sharp for text: gives up frame rate first"),
    FRAMERATE(2, "Frame rate", "keeps the frames per second: gives up quality, then resolution, and shows artefacts rather than freezing"),
    SMOOTH(3, "Smooth", "keeps a steady pace: halves the frame rate once, waits for lost pieces");

    /** How it is written in settings and on the command line. */
    val key: String get() = name.lowercase()

    companion object {
        val DEFAULT = SMOOTH

        fun byId(id: Int): WfssProfile? = entries.firstOrNull { it.id == id }

        /** The profile with this name, as typed or as stored; the default for anything else. */
        fun named(name: String?): WfssProfile {
            val wanted = name?.lowercase()?.filter { it.isLetter() } ?: return DEFAULT
            return entries.firstOrNull {
                it.name.lowercase() == wanted || it.label.lowercase().filter { c -> c.isLetter() } == wanted
            } ?: DEFAULT
        }
    }
}

/**
 * One dimension of the picture (scale in percent, frames per second, bits
 * per second): either fixed, or Auto between a minimum and a maximum. In
 * Auto, fixed is where it starts. A maximum of 0 means no maximum.
 */
data class WfssDim(val auto: Boolean, val fixed: Long, val min: Long, val max: Long) {

    /** The highest value it may take; 0 when Auto has no maximum. */
    val high: Long get() = if (auto) max else fixed

    /** The lowest value it may take. */
    val low: Long get() = if (auto) min else fixed

    fun allows(value: Long): Boolean = if (!auto) value == fixed else value >= min && (max <= 0 || value <= max)

    fun clamp(value: Long): Long {
        if (!auto) return fixed
        val top = if (max > 0) max else Long.MAX_VALUE
        return value.coerceIn(min, max(min, top))
    }

    /** 13 bytes: mode (0 auto, 1 fixed), fixed, min, max. */
    fun encode(): ByteArray {
        val b = ByteArray(13)
        b[0] = if (auto) 0 else 1
        Bytes.put32(b, 1, fixed.coerceIn(0L, 0xFFFFFFFFL))
        Bytes.put32(b, 5, min.coerceIn(0L, 0xFFFFFFFFL))
        Bytes.put32(b, 9, max.coerceIn(0L, 0xFFFFFFFFL))
        return b
    }

    companion object {
        fun pinned(value: Long) = WfssDim(false, value, value, value)

        fun free(min: Long, max: Long) = WfssDim(true, max, min, max)

        fun decode(b: ByteArray): WfssDim? {
            if (b.size < 13) return null
            val auto = b[0].toInt() == 0
            val fixed = Bytes.u32(b, 1)
            val low = Bytes.u32(b, 5)
            val high = Bytes.u32(b, 9)
            if (auto && high > 0 && low > high) return null
            return WfssDim(auto, fixed, low, high)
        }
    }
}

/** Sound: Auto, always PCM, or always Opus (at a bitrate, or 0 for the automatic one). */
data class WfssAudioPref(val mode: Int, val bitrate: Long) {
    companion object {
        const val AUTO = 0
        const val PCM = 1
        const val OPUS = 2
    }
}

data class WfssPrefs(
    val profile: WfssProfile,
    val scale: WfssDim,
    val fps: WfssDim,
    val bitrate: WfssDim,
    val audio: WfssAudioPref
) {

    fun message(): WfssPrefsMessage = WfssPrefsMessage(profile.id, scale, fps, bitrate, audio)

    /**
     * What the receiver asked for, inside what this side allows. A receiver
     * may pick the profile, and may only narrow the rest: it can never make
     * the transmitter use more than its person allowed.
     */
    fun restrict(request: WfssPrefsMessage?): WfssPrefs {
        if (request == null) return this
        val chosen = WfssProfile.byId(request.profile) ?: profile
        return WfssPrefs(
            profile = chosen,
            scale = narrow(scale, request.scale),
            fps = narrow(fps, request.fps),
            bitrate = narrow(bitrate, request.bitrate),
            audio = narrowAudio(audio, request.audio)
        )
    }

    companion object {

        /** The preferences in force as a transmitter announced them; what it left out comes from the fallback. */
        fun from(message: WfssPrefsMessage, fallback: WfssPrefs): WfssPrefs = WfssPrefs(
            profile = WfssProfile.byId(message.profile) ?: fallback.profile,
            scale = message.scale ?: fallback.scale,
            fps = message.fps ?: fallback.fps,
            bitrate = message.bitrate ?: fallback.bitrate,
            audio = message.audio ?: fallback.audio
        )

        private fun top(d: WfssDim): Long = if (d.high > 0) d.high else Long.MAX_VALUE

        fun narrow(mine: WfssDim, theirs: WfssDim?): WfssDim {
            if (theirs == null || !mine.auto) return mine
            val lo = max(mine.min, theirs.low)
            val hi = min(top(mine), top(theirs))
            if (lo > hi) return WfssDim.pinned(mine.clamp(hi))
            if (!theirs.auto) return WfssDim.pinned(theirs.fixed.coerceIn(lo, hi))
            val start = mine.fixed.coerceIn(lo, hi)
            return WfssDim(true, start, lo, if (hi == Long.MAX_VALUE) 0L else hi)
        }

        private fun narrowAudio(mine: WfssAudioPref, theirs: WfssAudioPref?): WfssAudioPref {
            if (theirs == null) return mine
            if (mine.mode == WfssAudioPref.PCM || theirs.mode == WfssAudioPref.PCM) return WfssAudioPref(WfssAudioPref.PCM, 0)
            val mode = if (theirs.mode == WfssAudioPref.OPUS || mine.mode == WfssAudioPref.OPUS) WfssAudioPref.OPUS else WfssAudioPref.AUTO
            val rate = when {
                theirs.bitrate <= 0 -> mine.bitrate
                mine.bitrate <= 0 -> theirs.bitrate
                else -> min(mine.bitrate, theirs.bitrate)
            }
            return WfssAudioPref(mode, rate)
        }
    }
}

/** How much a picture needs, in bits per pixel per frame. */
object WfssQuality {

    /** Scales the adaptation steps through, in percent. */
    val SCALE_LADDER = listOf(100, 75, 67, 50, 40, 33, 25)

    /** Frame rates the adaptation steps through. Never below 5: the pointer would seem stuck. */
    val FPS_LADDER = listOf(60, 30, 20, 15, 10, 5)

    const val MIN_FPS = 5

    fun target(codec: Int): Double = if (codec == Wfss.CODEC_H265) 0.07 else 0.10

    fun minimum(codec: Int): Double = if (codec == Wfss.CODEC_H265) 0.035 else 0.05

    /** A ceiling for the bitrate when the person set none: twice what the picture needs to look right. */
    fun generousBitrate(codec: Int, width: Int, height: Int, fps: Int): Long {
        val pixels = max(1L, width.toLong() * height.toLong())
        val wanted = (target(codec) * 2.0 * pixels * max(1, fps)).toLong()
        return wanted.coerceIn(2_000_000L, 80_000_000L)
    }

    fun bpp(bitrate: Long, width: Int, height: Int, scale: Int, fps: Int): Double {
        val w = max(1.0, width * scale / 100.0)
        val h = max(1.0, height * scale / 100.0)
        return bitrate / (w * h * max(1, fps))
    }
}

/**
 * Turns the bandwidth left for the picture into encoder targets: bitrate,
 * frame rate and scale, in the order the profile allows, with the reaction
 * times of the specification. Only dimensions in Auto are ever touched.
 */
class WfssAdapter(
    private val width: Int,
    private val height: Int,
    private val nominalFps: Int,
    private val codec: Int,
    prefs: WfssPrefs
) {

    var prefs: WfssPrefs = prefs
        set(value) {
            field = value
            ladders()
            fpsIndex = fpsIndex.coerceIn(0, fpsSteps.size - 1)
            scaleIndex = scaleIndex.coerceIn(0, scaleSteps.size - 1)
        }

    private var fpsSteps: List<Int> = emptyList()
    private var scaleSteps: List<Int> = emptyList()
    private var fpsIndex = 0
    private var scaleIndex = 0

    var bitrate = 0L
        private set

    val fps: Int get() = fpsSteps[fpsIndex]
    val scale: Int get() = scaleSteps[scaleIndex]

    /** True when even the lowest the limits allow does not fit: frames will be dropped. */
    var starved = false
        private set

    private var fpsHigherSinceUs = 0L
    private var scaleLowerSinceUs = 0L
    private var scaleHigherSinceUs = 0L
    private var lastScaleChangeUs = Long.MIN_VALUE / 2

    init {
        ladders()
        fpsIndex = 0
        scaleIndex = 0
        bitrate = prefs.bitrate.clamp(prefs.bitrate.fixed)
    }

    private fun ladders() {
        val f = prefs.fps
        val top = if (f.auto) min(if (f.max > 0) f.max else nominalFps.toLong(), nominalFps.toLong()).toInt() else f.fixed.toInt()
        fpsSteps = if (!f.auto) {
            listOf(max(1, f.fixed.toInt()))
        } else {
            val floor = max(WfssQuality.MIN_FPS.toLong(), f.min).toInt()
            val steps = (listOf(max(1, top)) + WfssQuality.FPS_LADDER.filter { it < top && it >= floor }).distinct()
            steps.ifEmpty { listOf(max(1, top)) }
        }
        val s = prefs.scale
        scaleSteps = if (!s.auto) {
            listOf(s.fixed.toInt().coerceIn(10, 100))
        } else {
            val hi = (if (s.max > 0) s.max else 100L).toInt().coerceIn(10, 100)
            val lo = s.min.toInt().coerceIn(10, hi)
            val steps = (listOf(hi) + WfssQuality.SCALE_LADDER.filter { it < hi && it >= lo }).distinct()
            steps.ifEmpty { listOf(hi) }
        }
    }

    private class Step(val scale: Int, val fps: Int, val bpp: Double)

    /** The configurations the profile goes through, from the best to the poorest, each with the quality it needs. */
    private fun sequence(): List<Step> {
        val target = WfssQuality.target(codec)
        val least = WfssQuality.minimum(codec)
        val out = ArrayList<Step>()
        val topFps = fpsSteps.first()
        when (prefs.profile) {
            WfssProfile.READING -> {
                for (s in scaleSteps) {
                    for (f in fpsSteps) out.add(Step(s, f, target * 0.7))
                    out.add(Step(s, fpsSteps.last(), least))
                }
            }
            WfssProfile.FRAMERATE -> {
                for (s in scaleSteps) out.add(Step(s, topFps, least))
                for (f in fpsSteps.drop(1)) out.add(Step(scaleSteps.last(), f, least))
            }
            WfssProfile.SMOOTH -> {
                val half = fpsSteps.firstOrNull { it <= topFps / 2 } ?: fpsSteps.last()
                out.add(Step(scaleSteps.first(), topFps, least))
                for (s in scaleSteps) out.add(Step(s, half, least))
                for (f in fpsSteps.filter { it < half }) out.add(Step(scaleSteps.last(), f, least))
            }
        }
        return out
    }

    private fun ideal(budget: Long): Pair<Int, Int> {
        val steps = sequence()
        val chosen = steps.firstOrNull { WfssQuality.bpp(budget, width, height, it.scale, it.fps) >= it.bpp } ?: steps.last()
        return Pair(scaleSteps.indexOf(chosen.scale).coerceAtLeast(0), fpsSteps.indexOf(chosen.fps).coerceAtLeast(0))
    }

    /**
     * Follows the budget. During the start-up only the bitrate moves: the
     * estimate is about to change. Returns true when frame rate or scale
     * changed.
     */
    fun update(budget: Long, nowUs: Long, settling: Boolean): Boolean {
        val b = prefs.bitrate
        bitrate = if (b.auto) b.clamp(budget) else b.fixed
        starved = !b.auto && budget < b.fixed * 9 / 10

        if (settling) return false

        val (downScale, downFps) = ideal(budget)
        // Going up needs a margin, so a budget on the edge does not flap.
        val (upScale, upFps) = ideal(budget * 4 / 5)
        val beforeFps = fpsIndex
        val beforeScale = scaleIndex

        // Frame rate: down at once, up after 3 s of room.
        if (downFps > fpsIndex) {
            fpsIndex = downFps
            fpsHigherSinceUs = 0
        } else if (upFps < fpsIndex) {
            if (fpsHigherSinceUs == 0L) fpsHigherSinceUs = nowUs
            if (nowUs - fpsHigherSinceUs >= FPS_UP_US) {
                fpsIndex = upFps
                fpsHigherSinceUs = 0
            }
        } else {
            fpsHigherSinceUs = 0
        }

        // Scale: down after 2 s short, up after 10 s of room, one change every 5 s.
        if (downScale > scaleIndex) {
            scaleHigherSinceUs = 0
            if (scaleLowerSinceUs == 0L) scaleLowerSinceUs = nowUs
            if (nowUs - scaleLowerSinceUs >= SCALE_DOWN_US && nowUs - lastScaleChangeUs >= SCALE_GAP_US) {
                scaleIndex = downScale
                scaleLowerSinceUs = 0
                lastScaleChangeUs = nowUs
            }
        } else if (upScale < scaleIndex) {
            scaleLowerSinceUs = 0
            if (scaleHigherSinceUs == 0L) scaleHigherSinceUs = nowUs
            if (nowUs - scaleHigherSinceUs >= SCALE_UP_US && nowUs - lastScaleChangeUs >= SCALE_GAP_US) {
                scaleIndex = upScale
                scaleHigherSinceUs = 0
                lastScaleChangeUs = nowUs
            }
        } else {
            scaleLowerSinceUs = 0
            scaleHigherSinceUs = 0
        }

        if (b.auto) {
            val last = sequence().last()
            starved = WfssQuality.bpp(budget, width, height, last.scale, last.fps) < last.bpp &&
                scaleIndex == scaleSteps.size - 1 && fpsIndex == fpsSteps.size - 1
        }
        return fpsIndex != beforeFps || scaleIndex != beforeScale
    }

    private companion object {
        const val FPS_UP_US = 3_000_000L
        const val SCALE_DOWN_US = 2_000_000L
        const val SCALE_UP_US = 10_000_000L
        const val SCALE_GAP_US = 5_000_000L
    }
}

/**
 * Chooses the WFAS payload from the bandwidth, with the thresholds of the
 * specification: PCM with room to spare, Opus at a bitrate that steps down
 * with the estimate, and no change in between so it does not flap.
 */
class WfssAudioPolicy(
    private val pref: WfssAudioPref,
    private val opusAgreed: Boolean,
    private val sampleRate: Int,
    private val channels: Int
) {

    data class Choice(val encoding: Int, val bitrate: Long, val channels: Int) {
        fun same(other: Choice): Boolean = this == other
    }

    var current = Choice(Wfss.AUDIO_PCM, 0, channels)
        private set

    private var richSinceUs = 0L
    private var changedAtUs = Long.MIN_VALUE / 2

    /** What the sound costs on the wire, headers included. */
    fun nominalBps(): Long {
        val perPacket = (WFAS_HEADER + IP_UDP) * 8L
        return if (current.encoding == Wfss.AUDIO_OPUS) {
            current.bitrate + perPacket * OPUS_PACKETS_PER_SECOND
        } else {
            val payload = sampleRate.toLong() * channels * 16
            val packets = (sampleRate.toLong() * channels * 2 + PCM_PAYLOAD - 1) / PCM_PAYLOAD
            payload + perPacket * packets
        }
    }

    fun adopted(choice: Choice, nowUs: Long) {
        current = choice
        changedAtUs = nowUs
    }

    private fun opus(bitrate: Long, mono: Boolean): Choice {
        val wanted = if (pref.bitrate > 0) min(pref.bitrate, bitrate) else bitrate
        return Choice(Wfss.AUDIO_OPUS, wanted.coerceIn(16_000L, 128_000L), if (mono || channels < 2) 1 else 2)
    }

    fun decide(totalBps: Long, nowUs: Long): Choice {
        val pcm = Choice(Wfss.AUDIO_PCM, 0, channels)
        if (!opusAgreed || sampleRate != 48000 || pref.mode == WfssAudioPref.PCM) return pcm

        if (totalBps >= RICH_BPS) {
            if (richSinceUs == 0L) richSinceUs = nowUs
        } else {
            richSinceUs = 0
        }

        val tiered = when {
            totalBps < 500_000L -> opus(32_000L, true)
            totalBps < 1_000_000L -> opus(64_000L, false)
            else -> opus(128_000L, false)
        }

        val wanted = when {
            pref.mode == WfssAudioPref.OPUS -> tiered
            richSinceUs != 0L && nowUs - richSinceUs >= RICH_FOR_US -> pcm
            totalBps < POOR_BPS -> tiered
            // Between the two thresholds the encoding in use stays.
            current.encoding == Wfss.AUDIO_OPUS -> tiered
            else -> pcm
        }

        // One change at a time: every change costs a short silence.
        if (!wanted.same(current) && nowUs - changedAtUs < MIN_GAP_US && wanted.encoding == current.encoding) return current
        if (!wanted.same(current) && nowUs - changedAtUs < MIN_GAP_US && wanted.encoding == Wfss.AUDIO_PCM) return current
        return wanted
    }

    private companion object {
        const val WFAS_HEADER = 10
        const val IP_UDP = 28
        const val PCM_PAYLOAD = 1390
        const val OPUS_PACKETS_PER_SECOND = 50
        const val RICH_BPS = 12_000_000L
        const val RICH_FOR_US = 10_000_000L
        const val POOR_BPS = 8_000_000L
        const val MIN_GAP_US = 3_000_000L
    }
}
