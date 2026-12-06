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

import java.util.ArrayDeque

/*
 * Module: core/playout (shared with Android byte for byte, but the package)
 *
 * Synchronised playback of the sound received, always on: every device that
 * watches the same sharing plays each sample at the same moment, so that
 * several devices in one room do not echo each other. It follows the
 * synchronised playback of WFAS v3 (its section 10.6) and the playout of
 * WiFi Audio Streaming (Wfas3Playout, Wfas3Player, same author), inside the
 * applications only: nothing new travels in WFSS (DEVIATIONS.md).
 *
 * The clock. WFAS v3 measures the offset of the clocks with TIME_REQ and
 * TIME_RESP; WFSS has no such exchange (its instants have random origins
 * and are never compared, sections 20 and 21). What every AUDIO datagram of
 * WFSS carries is the capture instant on the clock of T, so a receiver sees
 * (its arrival) - (capture) = the offset of the two clocks + the time the
 * sound took. The smallest of these is the offset plus the fastest path,
 * which is almost the same for every device of one network: SyncClock
 * keeps it as WFAS v3 keeps its offset (the smallest of the first 10 s,
 * then moved towards the smallest of each second by at most 0.5 ms per
 * second, 500 ppm), and the instant of a sample is capture + that + D.
 * D is that of WFAS v3: it grows on lateness (D + lateness + 5 ms, at most
 * 200 ms, or the floor if higher) and falls by 5 ms after 30 s without,
 * never below its floor.
 * Here the floor and the start are the sound delay of the settings (30 ms
 * at least), so that the person keeps that knob.
 *
 * The playout: what is late is dropped (never played out of time), what is
 * early waits, a small steady error is corrected by dropping or repeating
 * one sample in 2000 (500 ppm), and every jump glides over 2 ms instead of
 * clicking. The player hands the output blocks of 5 ms for the instant at
 * which they will be heard (now + what the output still holds).
 */

/** The microseconds of the clock every part of the playout uses: monotonic. */
fun playoutNowUs(): Long = System.nanoTime() / 1000L

/** The offset of the clocks and the delay D, as in WFAS v3 10.6 (see the module comment). */
class SyncClock(delayMs: Int) {
    private val floorUs = delayMs.coerceIn(30, 250) * 1000L
    private val maxUs = maxOf(MAX_US, floorUs)
    private var startUs = 0L
    private var estimate = 0L
    private var winMin = Long.MAX_VALUE
    private var winStart = 0L
    private var lastMove = 0L
    private var lastLate = 0L
    private var lastLower = 0L

    /** D, microseconds: what is kept beyond the fastest path. */
    @Volatile
    var delayUs: Long = floorUs
        private set

    /** A packet captured at [captureUs] (clock of T) arrived at [localUs] (this clock). */
    @Synchronized
    fun sample(captureUs: Long, localUs: Long) {
        val d = localUs - captureUs
        if (startUs == 0L) {
            startUs = localUs
            estimate = d
            winStart = localUs
            lastMove = localUs
            lastLower = localUs
            return
        }
        // The first 10 s: the smallest seen.
        if (localUs - startUs < FAST_US) {
            if (d < estimate) estimate = d
            return
        }
        if (d < winMin) winMin = d
        if (localUs - winStart >= WINDOW_US) {
            // Towards the smallest of the last second, at most 500 ppm of the time since the last move.
            val step = (localUs - lastMove) / PPM_DIVISOR
            estimate += (winMin - estimate).coerceIn(-step, step)
            lastMove = localUs
            winMin = Long.MAX_VALUE
            winStart = localUs
        }
        if (localUs - maxOf(lastLate, lastLower) >= CALM_US && delayUs > floorUs) {
            delayUs = maxOf(floorUs, delayUs - STEP_US)
            lastLower = localUs
        }
    }

    /** The instant (this clock) at which the sample captured at [captureUs] is heard. */
    @Synchronized
    fun target(captureUs: Long): Long = captureUs + estimate + delayUs

    /** Audio was [lateUs] late at [nowUs]: D grows. */
    @Synchronized
    fun late(lateUs: Long, nowUs: Long) {
        delayUs = minOf(maxUs, delayUs + lateUs + STEP_US)
        lastLate = nowUs
    }

    private companion object {
        const val FAST_US = 10_000_000L
        const val WINDOW_US = 1_000_000L
        const val PPM_DIVISOR = 2_000L
        const val CALM_US = 30_000_000L
        const val STEP_US = 5_000L
        const val MAX_US = 200_000L
    }
}

/**
 * Playout buffer (Wfas3Playout of WiFi Audio Streaming, its synchronised
 * part): frames come in with the instant they must be heard; the player
 * pulls blocks for the instant they will actually be heard.
 */
class Playout(val channels: Int, val rate: Int, private val onLate: (Long) -> Unit) {
    private class Chunk(val targetUs: Long, val pcm: ShortArray, val frames: Int) {
        var read = 0
    }

    private val queue = ArrayDeque<Chunk>()
    private val lock = Any()
    private var slipCounter = 0
    private var lastLateReport = 0L

    /** Most audio kept ahead (protects memory if the player stalls). */
    private val maxQueuedUs = 2_000_000L

    fun pushAt(targetUs: Long, pcm: ShortArray, frames: Int) {
        if (frames <= 0) return
        val copy = pcm.copyOf(frames * channels)
        synchronized(lock) {
            queue.addLast(Chunk(targetUs, copy, frames))
            // Bounded in time and in number, whatever instants arrive.
            while (queue.size > 1 && (queue.size > MAX_CHUNKS || queue.peekLast().targetUs - queue.peekFirst().targetUs > maxQueuedUs)) {
                queue.removeFirst().pcm.fill(0)
            }
        }
    }

    /** Everything waiting is let go and wiped. */
    fun clear() {
        synchronized(lock) {
            for (c in queue) c.pcm.fill(0)
            queue.clear()
            prev.fill(0)
            ramp = 0
            playing = false
            broken = false
        }
    }

    // De-click (player thread, lock held): every jump glides from the last
    // sample written to the new one over [glide] samples.
    private val prev = IntArray(channels)
    private val from = IntArray(channels)
    private var ramp = 0
    private var playing = false
    private var broken = false
    private val glide = maxOf(1, rate / 500)

    private fun startGlide() {
        for (c in 0 until channels) from[c] = prev[c]
        ramp = glide
    }

    private fun put(dst: ShortArray, o: Int, src: ShortArray?, si: Int) {
        val di = o * channels
        for (c in 0 until channels) {
            val x = if (src == null) 0 else src[si + c].toInt()
            val v = if (ramp > 0) (from[c] * ramp + x * (glide - ramp)) / glide else x
            dst[di + c] = v.toShort()
            prev[c] = v
        }
        if (ramp > 0) ramp--
    }

    private fun toSilence() {
        if (playing) {
            startGlide()
            playing = false
        }
    }

    /** Fills [dst] with [frames] samples per channel to be heard at [playUs]. True if any sound was written. */
    fun pull(dst: ShortArray, frames: Int, playUs: Long): Boolean {
        var any = false
        var report = 0L
        synchronized(lock) {
            var o = 0
            var lateUs = 0L
            while (o < frames) {
                val head = queue.peekFirst()
                if (head == null) {
                    toSilence()
                    while (o < frames) put(dst, o++, null, 0)
                    break
                }
                val tNow = playUs + o * 1_000_000L / rate
                val expected = head.targetUs + head.read * 1_000_000L / rate
                val err = tNow - expected
                if (err > LATE_US) {
                    // What should already have been heard is dropped.
                    val drop = minOf(head.frames - head.read, ((err * rate) / 1_000_000L).toInt().coerceAtLeast(1))
                    head.read += drop
                    if (head.read >= head.frames) queue.removeFirst().pcm.fill(0)
                    lateUs = maxOf(lateUs, err)
                    broken = true
                    continue
                }
                if (err < -EARLY_US) {
                    val wait = minOf(((-err) * rate / 1_000_000L).toInt().coerceAtLeast(1), frames - o)
                    toSilence()
                    repeat(wait) { put(dst, o++, null, 0) }
                    continue
                }
                if (!playing || broken) {
                    startGlide()
                    playing = true
                    broken = false
                }
                var step = 1
                var again = false
                if (++slipCounter >= SLIP_EVERY) {
                    slipCounter = 0
                    if (err > FINE_US && head.frames - head.read > 1) step = 2 else if (err < -FINE_US) again = true
                }
                put(dst, o, head.pcm, head.read * channels)
                any = true
                o++
                if (!again) {
                    head.read += step
                    if (head.read >= head.frames) queue.removeFirst().pcm.fill(0)
                }
            }
            if (lateUs > 0L && playUs - lastLateReport > 100_000L) {
                lastLateReport = playUs
                report = lateUs
            }
        }
        // Outside the lock, so that whoever reports never waits on this one.
        if (report > 0L) runCatching { onLate(report) }
        return any
    }

    private companion object {
        const val LATE_US = 20_000L
        const val EARLY_US = 20_000L
        const val FINE_US = 1_000L
        const val SLIP_EVERY = 2000
        /** 2 s of 20 ms frames, with room. */
        const val MAX_CHUNKS = 150
    }
}

/**
 * Hands [playout] to [speaker] in blocks of 5 ms, on a thread of its own,
 * keeping about [aheadUs] written and not yet heard (the speakers of both
 * apps drop rather than block, so the player waits for room itself).
 */
class PlayoutPlayer(
    private val speaker: WfssSpeaker,
    private val playout: Playout,
    private val aheadUs: Long
) {
    @Volatile
    private var running = false
    private var thread: Thread? = null

    fun start() {
        if (running) return
        running = true
        thread = Thread({ loop() }, "wfss-playout").apply {
            isDaemon = true
            priority = Thread.MAX_PRIORITY
            start()
        }
    }

    private fun loop() {
        val rate = playout.rate
        val channels = playout.channels
        val block = maxOf(1, rate / 200)
        val buf = ShortArray(block * channels)
        try {
            while (running) {
                val held = speaker.pendingFrames() * 1_000_000L / rate
                if (held > aheadUs) {
                    Thread.sleep(2)
                    continue
                }
                playout.pull(buf, block, playoutNowUs() + held)
                speaker.write(buf, block * channels)
            }
        } catch (e: InterruptedException) {
            // stopping
        } catch (e: Exception) {
            // The output went away: the session ends it.
        } finally {
            buf.fill(0)
        }
    }

    fun stop() {
        running = false
        thread?.let { if (it !== Thread.currentThread()) runCatching { it.join(500) } }
        thread = null
        playout.clear()
    }
}

/**
 * The synchronised sound of one session: [push] each decoded frame with the
 * instant it arrived, [close] at the end. [delayMs] is the sound delay of the
 * settings, the floor of D.
 */
class SyncedSound(
    private val speaker: WfssSpeaker,
    channels: Int,
    rate: Int,
    delayMs: Int,
    aheadUs: Long = AHEAD_US
) {
    private val clock = SyncClock(delayMs)
    private val playout = Playout(channels, rate) { late -> clock.late(late, playoutNowUs()) }
    private val player = PlayoutPlayer(speaker, playout, aheadUs).also { it.start() }

    /** A frame captured at [captureUs] (clock of the sharing device), arrived at [arrivedUs] (playoutNowUs). */
    fun push(captureUs: Long, arrivedUs: Long, pcm: ShortArray, frames: Int) {
        clock.sample(captureUs, arrivedUs)
        playout.pushAt(clock.target(captureUs), pcm, frames)
    }

    /** D in use, milliseconds, for the trace. */
    fun delayMs(): Long = clock.delayUs / 1000

    fun close() {
        player.stop()
        runCatching { speaker.close() }
    }

    companion object {
        /** Written to the output ahead of time: small, so that what is heard follows the clock closely. */
        const val AHEAD_US = 25_000L
    }
}

/**
 * The instant each captured sample was made, for the sending side, on the
 * clock its caller reads (the raw clock of the host, WfssHost.nowUs). The capture hands samples in chunks and the encoder
 * hands packets in bursts: stamping a packet with the time it left the
 * encoder gives instants 20 or 40 ms off, and a synchronised receiver drops
 * or delays the sound by as much (heard as crackles). Sample n was made at
 * zero + n / rate; zero is (time of a read) - (samples read so far), whose
 * smallest value is the read that waited for fresh sound. It is kept as the
 * offset of SyncClock is (smallest of the first 2 s, then moved towards the
 * smallest of each second by at most 500 ppm, for the drift of the sound
 * card against the system clock).
 */
class SampleClock(private val rate: Int) {
    private var started = 0L
    private var zero = 0L
    private var winMin = Long.MAX_VALUE
    private var winStart = 0L
    private var lastMove = 0L

    /** [total] samples per channel have been read, the last one at [nowUs]. */
    fun read(total: Long, nowUs: Long) {
        val z = nowUs - total * 1_000_000L / rate
        if (started == 0L) {
            started = nowUs
            zero = z
            winStart = nowUs
            lastMove = nowUs
            return
        }
        if (nowUs - started < FAST_US) {
            if (z < zero) zero = z
            return
        }
        if (z < winMin) winMin = z
        if (nowUs - winStart >= WINDOW_US) {
            val step = (nowUs - lastMove) / PPM_DIVISOR
            zero += (winMin - zero).coerceIn(-step, step)
            lastMove = nowUs
            winMin = Long.MAX_VALUE
            winStart = nowUs
        }
    }

    /** When sample [n] was made. */
    fun instantUs(n: Long): Long = zero + n * 1_000_000L / rate

    /** How long the sound read last ([total] samples, at [nowUs]) had been waiting in the capture. */
    fun backlogUs(total: Long, nowUs: Long): Long = (nowUs - instantUs(total)).coerceAtLeast(0L)

    private companion object {
        const val FAST_US = 2_000_000L
        const val WINDOW_US = 1_000_000L
        const val PPM_DIVISOR = 2_000L
    }
}

/**
 * Keeps the sound read from the capture fresh: when what is read had waited
 * more than [HIGH_US] (the sending thread was held up, the capture filled),
 * the rest is skipped until it is under [LOW_US], instead of being sent late
 * for as long as the sharing lasts.
 */
class CaptureCatchUp {
    private var skipping = false

    /** True if the chunk just read must be skipped. */
    fun skip(backlogUs: Long): Boolean {
        if (skipping) {
            if (backlogUs < LOW_US) skipping = false
        } else if (backlogUs > HIGH_US) {
            skipping = true
        }
        return skipping
    }

    private companion object {
        const val HIGH_US = 80_000L
        const val LOW_US = 25_000L
    }
}
